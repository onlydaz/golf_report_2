use super::failure::Failure;
use super::transfer::{check_connection, ensure_stopped, Outcome, RecipeTransfer, TransferError, TransferReport};
use super::{
    model::{Recipe, RecipeSummary, SaveRecipe},
    store,
};
use crate::db::DbPool;
use crate::plc::{PlcHandle, PlcStatus};
use crate::production::{Mode, Production, Snapshot};
use tauri::{Emitter, State};

#[tauri::command]
pub async fn recipe_list(
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
) -> Result<Vec<RecipeSummary>, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    store::list(&db.get()?).await
}

#[tauri::command]
pub async fn recipe_get(
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    sku: String,
) -> Result<Recipe, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    store::get(&db.get()?, &sku).await
}

#[tauri::command]
pub async fn recipe_create(
    app: tauri::AppHandle,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
    customer: String,
    sku: String,
) -> Result<RecipeSummary, String> {
    let log_sku = sku.clone();
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<RecipeSummary, String> = async {
        let _access = auth.require(&db, crate::auth::Role::Admin).await?;
        log_actor = _access.log_actor();
        let _operation = lifecycle.operation()?;
        let summary = store::create(&db.get()?, &customer, &sku).await?;
        let _ = app.emit("recipe://changed", ());
        Ok(summary)
    }.await;
    let level = if result.is_ok() { "INFO" } else { "ERROR" };
    let detail = if result.is_ok() { "success" } else { "failed" };
    crate::logging::Entry::new(level, "Danh mục", "catalog_create", &format!("Thêm khách hàng/SKU: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context { sku: Some(log_sku), ..Default::default() }).detail(detail).send();
    result
}

#[tauri::command]
pub async fn recipe_delete(
    app: tauri::AppHandle,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    production: State<'_, Production>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
    sku: String,
) -> Result<(), String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    let _transition = production.transition.try_lock()
        .map_err(|_| "Đang xử lý SKU hoặc công thức. Vui lòng chờ.")?;
    if production.get().selection.as_ref().is_some_and(|selection| selection.sku == sku) {
        return Err("Không thể xóa SKU đang được sử dụng để sản xuất.".into());
    }
    store::delete(&db.get()?, &sku).await?;
    let _ = app.emit("recipe://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn recipe_save(
    app: tauri::AppHandle,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    production: State<'_, Production>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
    recipe: SaveRecipe,
) -> Result<Recipe, String> {
    let log_sku = recipe.sku.clone();
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<Recipe, String> = async {
        let _access = auth.require(&db, crate::auth::Role::Leader).await?;
        log_actor = _access.log_actor();
        let _operation = lifecycle.operation()?;
        let _transition = production
            .transition
            .try_lock()
            .map_err(|_| "Đang nạp hoặc xác nhận công thức. Vui lòng chờ trước khi lưu.")?;
        let saved = store::save(&db.get()?, recipe).await?;
        let _ = app.emit("recipe://changed", ());
        Ok(saved)
    }.await;
    let level = if result.is_ok() { "INFO" } else { "ERROR" };
    let detail = match &result { Ok(recipe) => format!("recipe_rev={}", recipe.summary.recipe_rev), Err(_) => "failed".to_owned() };
    crate::logging::Entry::new(level, "Recipe", "recipe_save", &format!("Lưu công thức: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context { sku: Some(log_sku), ..Default::default() }).detail(detail).send();
    result
}

/// Confirm only saved parameters, while the existing collection boundary is held.
#[tauri::command]
pub async fn production_confirm(
    app: tauri::AppHandle,
    production: State<'_, Production>,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    transfer: State<'_, RecipeTransfer>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
    customer: String,
    sku: String,
) -> Result<Snapshot, TransferError> {
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<Snapshot, TransferError> = async {
        let _access = auth.require(&db, crate::auth::Role::Operator).await.map_err(TransferError::failed)?;
        let _session = auth.hold_session().await;
        log_actor = _session.log_actor();
        let _operation = lifecycle.operation().map_err(TransferError::failed)?;
        let _transition = production.transition.try_lock()
            .map_err(|_| TransferError::failed("Đang xử lý SKU hoặc công thức. Vui lòng chờ."))?;
        let pool = db.get().map_err(TransferError::failed)?;
        let recipe = load_recipe(&pool, &sku).await?;
        if recipe.summary.customer != customer {
            return Err(TransferError::failed("Mã hàng không thuộc khách hàng đã chọn."));
        }
        confirm_selection(&app, &production, &plc, &transfer, &lifecycle, &pool, &recipe).await?;
        Ok(production.get())
    }.await;
    let (level, outcome) = match &result {
        Ok(_) => ("INFO", "success"),
        Err(error) if error.kind == Outcome::Unknown => ("WARN", "unknown"),
        Err(_) => ("ERROR", "failed"),
    };
    crate::logging::Entry::new(level, "SKU", "production_confirm",
        &format!("Xác nhận hoặc chuyển SKU sản xuất: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context {
            sku: Some(sku), production_session: result.as_ref().ok().map(|s| s.session_id.clone()),
            ..Default::default()
        }).detail(outcome).send();
    result.map_err(|mut error| {
        error.failure = error.failure.confirmation();
        error.failure.log(&error.message);
        error
    })
}

#[tauri::command]
pub async fn recipe_apply(
    app: tauri::AppHandle,
    production: State<'_, Production>,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    transfer: State<'_, RecipeTransfer>,
    sku: String,
    recipe_rev: i32,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
) -> Result<TransferReport, TransferError> {
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<TransferReport, TransferError> = async {
        let _access = auth.require(&db, crate::auth::Role::Leader).await.map_err(TransferError::failed)?;
        let _session = auth.hold_session().await;
        log_actor = _session.log_actor();
        let _operation = lifecycle.operation().map_err(TransferError::failed)?;
        let _transition = production.transition.try_lock()
            .map_err(|_| TransferError::failed("Đang xử lý SKU hoặc công thức. Vui lòng chờ."))?;
        let pool = db.get().map_err(TransferError::failed)?;
        let recipe = load_recipe(&pool, &sku).await?;
        if !recipe.summary.configured || recipe.summary.recipe_rev != recipe_rev {
            return Err(TransferError::failed("Công thức chưa được lưu hoặc phiên bản đã thay đổi. Hãy tải lại trước khi nạp."));
        }
        confirm_selection(&app, &production, &plc, &transfer, &lifecycle, &pool, &recipe).await
    }.await;
    let (level, outcome) = match &result {
        Ok(_) => ("INFO", "success"),
        Err(error) if error.kind == Outcome::Unknown => ("WARN", "unknown"),
        Err(_) => ("ERROR", "failed"),
    };
    crate::logging::Entry::new(level, "Recipe", "recipe_apply",
        &format!("Nạp công thức và xác nhận SKU: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context { sku: Some(sku), ..Default::default() })
        .detail(format!("recipe_rev={recipe_rev}; outcome={outcome}")).send();
    if let Err(error) = &result { error.failure.log(&error.message); }
    result
}

async fn load_recipe(pool: &sqlx::PgPool, sku: &str) -> Result<Recipe, TransferError> {
    tokio::time::timeout(std::time::Duration::from_secs(10), store::get(pool, sku))
        .await
        .map_err(|_| TransferError::failed("Hết thời gian đọc công thức từ cơ sở dữ liệu."))?
        .map_err(TransferError::failed)
}

// Both entry points retain authorization, operation and transition guards throughout.
// Collection keeps the SKU/session captured at receipt, and stays paused until commit.
async fn confirm_selection(
    app: &tauri::AppHandle,
    production: &Production,
    plc: &PlcHandle,
    transfer: &RecipeTransfer,
    lifecycle: &crate::shutdown::Shutdown,
    pool: &sqlx::PgPool,
    recipe: &Recipe,
) -> Result<TransferReport, TransferError> {
    let words = if recipe.summary.configured { Some(transfer.prepare(recipe)?) } else { None };
    let mut connection = plc.subscribe_status();
    if *connection.borrow_and_update() != PlcStatus::Connected {
        return Err(TransferError::failed("PLC chưa kết nối."));
    }
    ensure_stopped(plc, &connection).await?;
    let _pause = lifecycle.pause_collection().await.map_err(TransferError::failed)?;
    ensure_drained(plc).await.map_err(|e| TransferError::failed(e).evidence(Failure::collection()))?;
    if let Some(words) = &words {
        if let Err(error) = transfer.apply(plc, words, &connection).await {
            if error.kind == Outcome::Unknown { production.uncertain(app); }
            return Err(error);
        }
    }
    let confirm: Result<(), TransferError> = async {
        // A save in another process must not change the identity of the parameters just written.
        let current = load_recipe(pool, &recipe.summary.sku).await?;
        if current.summary.recipe_rev != recipe.summary.recipe_rev
            || current.summary.configured != recipe.summary.configured
            || current.summary.customer != recipe.summary.customer
        {
            return Err(TransferError::failed("Công thức đã lưu thay đổi trong lúc xác nhận. Hãy tải lại trước khi thực hiện."));
        }
        ensure_drained(plc).await.map_err(|e| TransferError::failed(e).evidence(Failure::collection()))?;
        ensure_stopped(plc, &connection).await?;
        check_connection(&connection)?;
        let mode = if words.is_some() {
            Mode::Recipe { revision: Some(recipe.summary.recipe_rev) }
        } else { Mode::ExistingPlc };
        production.confirm(app, recipe.summary.customer.clone(), recipe.summary.sku.clone(), mode, &connection)
            .map_err(TransferError::failed)
    }.await;
    if let Err(error) = confirm {
        if words.is_some() {
            production.uncertain(app);
            return Err(error.after_write("D20020–D20291".into()));
        }
        return Err(error);
    }
    Ok(TransferReport {
        outcome: Outcome::Success,
        message: if words.is_some() {
            format!("Đã ghi công thức {} · phiên bản {} và xác nhận SKU sản xuất.", recipe.summary.sku, recipe.summary.recipe_rev)
        } else {
            format!("Đã xác nhận SKU {} sử dụng thông số hiện có của PLC.", recipe.summary.sku)
        },
        failure: None,
    })
}

pub(crate) async fn ensure_drained(plc: &PlcHandle) -> Result<(), String> {
    use crate::plc::registers::record;
    let control = crate::plc::control::read_control_area(plc)
        .await
        .map_err(|e| e.to_string())?;
    if control.format_version != 1
        || control.record_size != record::LEN as i16
        || control.buffer_count != record::COUNT as i16
    {
        return Err(
            "Chưa xác minh được cấu trúc dữ liệu PLC. Chưa thể chuyển SKU sản xuất.".into(),
        );
    }
    if control.data_ready != 0 || control.pc_read_done != 0 {
        return Err("PLC còn kết quả chưa được xác nhận hoặc chưa xóa ACK dữ liệu. Chưa thể chuyển SKU sản xuất.".into());
    }
    for index in 0..record::COUNT {
        let flags = plc
            .read_holding_registers(record::start(index) + record::STATUS, 1)
            .await
            .map_err(|e| e.to_string())?;
        if flags.len() != 1 || flags[0] & record::status::VALID != 0 {
            return Err("PLC còn bản ghi chưa xử lý. Chưa thể chuyển SKU sản xuất.".into());
        }
    }
    let final_control = crate::plc::control::read_control_area(plc)
        .await
        .map_err(|e| e.to_string())?;
    if final_control.data_ready != 0
        || final_control.pc_read_done != 0
        || final_control.total_count != control.total_count
        || final_control.pc_read_count != control.pc_read_count
    {
        return Err(
            "Dữ liệu PLC thay đổi trong lúc kiểm tra. Vui lòng dừng máy rồi thử lại.".into(),
        );
    }
    Ok(())
}


#[tauri::command]
pub async fn customer_list(auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>) -> Result<Vec<String>, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    store::customers(&db.get()?).await
}

#[tauri::command]
pub async fn customer_create(app: tauri::AppHandle, auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>,
    lifecycle: State<'_, crate::shutdown::Shutdown>, name: String) -> Result<(), String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    store::create_customer(&db.get()?, &name).await?;
    let _ = app.emit("recipe://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn customer_delete(app: tauri::AppHandle, auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>,
    lifecycle: State<'_, crate::shutdown::Shutdown>, name: String) -> Result<(), String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    store::delete_customer(&db.get()?, &name).await?;
    let _ = app.emit("recipe://changed", ());
    Ok(())
}
