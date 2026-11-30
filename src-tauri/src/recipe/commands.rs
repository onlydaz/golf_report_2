use super::transfer::{Outcome, RecipeTransfer, TransferError, TransferReport, TransferStatus};
use super::{
    model::{Recipe, RecipeSummary, SaveRecipe},
    store,
};
use crate::db::DbPool;
use crate::plc::{PlcHandle, PlcStatus};
use crate::production::{Mode, Production, Selection, Snapshot};
use tauri::{Emitter, State};

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;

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

/// Operator write entry point: load parameters only from the saved recipe, then
/// commit the production selection after verification. Never accept raw PLC writes.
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
) -> Result<Snapshot, String> {
    let log_sku = sku.clone();
    let mut log_actor = "Người vận hành".to_owned();
    let mut handshake_failure = None;
    let result: Result<Snapshot, String> = async {
        let _access = auth.require(&db, crate::auth::Role::Operator).await?;
        let _session = auth.hold_session().await;
        log_actor = _session.log_actor();
        let _operation = lifecycle.operation()?;
        let _transition = production
            .transition
            .try_lock()
            .map_err(|_| "Đang xử lý SKU hoặc công thức. Vui lòng chờ.")?;
        transfer.ensure_shutdown_safe()?;
        let pool = db.get()?;
        let recipe = store::get(&pool, &sku).await?;
        if recipe.summary.customer != customer {
            return Err("Mã hàng không thuộc khách hàng đã chọn.".into());
        }
        let mode = selection_mode(&recipe)?;
        let _pause = lifecycle.pause_collection().await?;
        let mut connection = plc.subscribe_status();
        let connection_state = connection.borrow_and_update().clone();
        if connection_state != PlcStatus::Connected {
            handshake_failure = Some(format!(
                "stage=before_handshake_read; kind=not_connected; state={connection_state:?}; PC_Cmd(D20000)=unavailable; PLC_Ack(D20001)=unavailable; PLC_Idle(D20002)=unavailable; handshake_not_read"
            ));
            return Err("PLC chưa kết nối.".into());
        }
        let status = transfer.status(&plc).await;
        invalidate_unknown_production(&app, &production, &status);
        verify_handshake(&status).inspect_err(|reason| {
            handshake_failure = Some(format!("stage=before_drain; reason={reason}; {}", status.failure_detail()));
        })?;
        ensure_drained(&plc).await?;
        // Do not commit from a status read taken before the data/ACK checks.
        let status = transfer.status(&plc).await;
        invalidate_unknown_production(&app, &production, &status);
        verify_handshake(&status).inspect_err(|reason| {
            handshake_failure = Some(format!("stage=after_drain; reason={reason}; {}", status.failure_detail()));
        })?;
        if recipe.summary.configured && !matches_recipe(&status, &recipe) {
            let report = apply_and_confirm(
                &app,
                &production,
                &plc,
                &transfer,
                &pool,
                &connection,
                &sku,
                recipe.summary.recipe_rev,
            )
            .await
            .map_err(|error| error.message)?;
            // A completed transfer can still report a PLC rejection or an uncertain result.
            if report.outcome != Outcome::Success {
                return Err(report.message);
            }
            return Ok(production.get());
        }
        production.confirm(&app, customer, sku, mode, &connection)?;
        Ok(production.get())
    }.await;
    let level = if result.is_ok() { "INFO" } else { "ERROR" };
    let detail = handshake_failure.as_deref().unwrap_or(if result.is_ok() { "success" } else { "failed" });
    crate::logging::Entry::new(level, "SKU", "production_confirm", &format!("Xác nhận hoặc chuyển SKU sản xuất: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context {
            sku: Some(log_sku), production_session: result.as_ref().ok().map(|snapshot| snapshot.session_id.clone()),
            ..Default::default()
        }).detail(detail).send();
    result
}

fn selection_mode(recipe: &Recipe) -> Result<Mode, String> {
    if !recipe.summary.configured {
        return Ok(Mode::ExistingPlc);
    }
    super::encode::encode(recipe)?;
    super::encode::check_result_capacity(recipe)?;
    Ok(Mode::Recipe {
        revision: Some(recipe.summary.recipe_rev),
    })
}

// A running production does not require Idle=1, but its confirmed parameters must remain known.
fn matches_usage(status: &TransferStatus, selection: &Selection, mode: &Mode) -> bool {
    !status.busy
        && !status.needs_reconcile
        && status.read_error.is_none()
        && status.handshake.as_ref().is_some_and(|h| {
            h.pc_cmd == 0
                && h.plc_ack == 0
                && match mode {
                    Mode::ExistingPlc => true,
                    Mode::Recipe { revision } => {
                        h.act_sku == selection.sku && Some(h.act_rev) == *revision
                    }
                }
        })
}

fn invalidate_unknown_production(
    app: &tauri::AppHandle,
    production: &Production,
    status: &TransferStatus,
) {
    let current = production.get();
    if current.error.is_none()
        && current
            .selection
            .as_ref()
            .is_some_and(|selection| !matches_usage(status, selection, &current.mode))
    {
        production.uncertain(app);
    }
}

fn handshake_ready(status: &TransferStatus) -> bool {
    !status.busy
        && !status.needs_reconcile
        && status.read_error.is_none()
        && status
            .handshake
            .as_ref()
            .is_some_and(|h| h.pc_cmd == 0 && h.plc_ack == 0 && h.plc_idle == 1)
}

fn verify_handshake(status: &TransferStatus) -> Result<(), String> {
    if handshake_ready(status) {
        return Ok(());
    }
    if status.read_error.is_some() {
        return Err("Không đọc hoặc giải mã được handshake PLC. Kiểm tra kết nối PLC và chi tiết nhật ký.".into());
    }
    if status.busy {
        return Err("Đang có thao tác công thức PLC; chưa thể xác minh handshake.".into());
    }
    let Some(h) = &status.handshake else {
        return Err("Chưa có dữ liệu handshake PLC để xác minh.".into());
    };
    let mut reasons = Vec::new();
    if h.plc_idle == 0 {
        reasons.push("Máy chưa dừng (PLC_Idle=0).");
    } else if h.plc_idle != 1 {
        reasons.push("Trạng thái PLC_Idle không hợp lệ; chưa xác nhận máy đã dừng.");
    }
    if h.pc_cmd != 0 || h.plc_ack != 0 {
        reasons.push("Handshake PLC chưa hoàn tất (PC_Cmd hoặc PLC_Ack chưa về 0).");
    } else if status.needs_reconcile {
        reasons.push("Handshake công thức cần được đối soát trước khi đổi SKU.");
    }
    Err(reasons.join(" "))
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
    let log_sku = sku.clone();
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<TransferReport, TransferError> = async {
        let _access = auth
            .require(&db, crate::auth::Role::Leader)
            .await
            .map_err(TransferError::failed)?;
        log_actor = _access.log_actor();
        let _operation = lifecycle.operation().map_err(TransferError::failed)?;
        let _transition = production
            .transition
            .try_lock()
            .map_err(|_| TransferError::failed("Đang xác nhận SKU sản xuất. Vui lòng chờ."))?;
        let pool = db.get().map_err(TransferError::failed)?;
        let _pause = lifecycle
            .pause_collection()
            .await
            .map_err(TransferError::failed)?;
        let mut connection = plc.subscribe_status();
        if *connection.borrow_and_update() != PlcStatus::Connected {
            return Err(TransferError::failed("PLC chưa kết nối."));
        }
        ensure_drained(&plc).await.map_err(TransferError::failed)?;
        apply_and_confirm(
            &app, &production, &plc, &transfer, &pool, &connection, &sku, recipe_rev,
        )
        .await
    }.await;
    let level = match &result { Ok(report) if report.outcome == Outcome::Success => "INFO", Ok(report) if report.outcome == Outcome::Unknown => "WARN", Err(error) if error.kind == Outcome::Unknown => "WARN", _ => "ERROR" };
    let detail = match &result {
        Ok(report) => format!("outcome={:?}; pc_cmd={}; plc_ack={}; act_rev={}", report.outcome, report.handshake.pc_cmd, report.handshake.plc_ack, report.handshake.act_rev),
        Err(error) => format!("outcome={:?}", error.kind),
    };
    crate::logging::Entry::new(level, "Recipe", "recipe_apply", &format!("Nạp và xác nhận công thức PLC: {}", if result.is_ok() && level == "INFO" { "thành công" } else { "không thành công hoặc chưa xác định" }))
        .actor(log_actor).context(crate::logging::Context { sku: Some(log_sku), ..Default::default() }).detail(detail).send();
    result
}

// Callers retain authorization, transition and collection-pause guards, and drain old results first.
async fn apply_and_confirm(
    app: &tauri::AppHandle,
    production: &Production,
    plc: &PlcHandle,
    transfer: &RecipeTransfer,
    pool: &sqlx::PgPool,
    connection: &tokio::sync::watch::Receiver<PlcStatus>,
    sku: &str,
    recipe_rev: i32,
) -> Result<TransferReport, TransferError> {
    let result = transfer.apply(plc, recipe_rev, store::get(pool, sku)).await;
    finish_production(app, production, plc, transfer, pool, connection, result).await
}

#[tauri::command]
pub async fn recipe_plc_status(
    app: tauri::AppHandle,
    production: State<'_, Production>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    transfer: State<'_, RecipeTransfer>,
) -> Result<TransferStatus, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    // Reuse the existing status request. No automatic apply/reconcile and no PLC writes.
    let Ok(_transition) = production.transition.try_lock() else {
        return Ok(transfer.status(&plc).await);
    };
    let mut connection = plc.subscribe_status();
    connection.borrow_and_update();
    let status = transfer.status(&plc).await;
    let snapshot = production.get();
    let Some(selection) = snapshot.selection else {
        return Ok(status);
    };
    // Keep the revision actually confirmed on the PLC, independent of later DB saves.
    let mut mode = snapshot.mode;
    if snapshot.error.is_none() {
        if !matches_usage(&status, &selection, &mode) {
            production.uncertain(&app);
        }
        return Ok(status);
    }
    production.uncertain(&app);
    if !handshake_ready(&status) {
        return Ok(status);
    }
    if matches!(mode, Mode::Recipe { revision: None }) {
        // Backward compatibility for selections saved before modes/revisions existed.
        let pool = db.get()?;
        let Ok(recipe) = store::get(&pool, &selection.sku).await else {
            return Ok(status);
        };
        if recipe.summary.customer != selection.customer
            || !matches_recipe(&status, &recipe)
            || super::encode::encode(&recipe).is_err()
            || super::encode::check_result_capacity(&recipe).is_err()
        {
            return Ok(status);
        }
        mode = Mode::Recipe {
            revision: Some(recipe.summary.recipe_rev),
        };
    }
    let matches_mode = |status: &TransferStatus| {
        handshake_ready(status) && matches_usage(status, &selection, &mode)
    };
    if !matches_mode(&status) {
        return Ok(status);
    }
    let Ok(_operation) = lifecycle.operation() else {
        return Ok(status);
    };
    let Ok(_pause) = lifecycle.pause_collection().await else {
        return Ok(status);
    };
    // Preserve the collection boundary used by manual confirmation. Re-read the
    // handshake after pausing; the earlier status alone is not commit evidence.
    let status = transfer.status(&plc).await;
    if matches_mode(&status)
        && ensure_drained(&plc).await.is_ok()
        && !connection.has_changed().unwrap_or(true)
        && *connection.borrow() == PlcStatus::Connected
    {
        // A final status read also protects the saved existing-PLC mode at reconnect.
        if matches_mode(&transfer.status(&plc).await) {
            production.confirm(&app, selection.customer, selection.sku, mode, &connection)?;
        }
    }
    Ok(status)
}

#[tauri::command]
pub async fn recipe_reconcile(
    app: tauri::AppHandle,
    production: State<'_, Production>,
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    transfer: State<'_, RecipeTransfer>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
) -> Result<TransferReport, TransferError> {
    let log_sku = String::new();
    let mut log_actor = "Người vận hành".to_owned();
    let result: Result<TransferReport, TransferError> = async {
        let _access = auth
            .require(&db, crate::auth::Role::Leader)
            .await
            .map_err(TransferError::failed)?;
        log_actor = _access.log_actor();
        let _operation = lifecycle.operation().map_err(TransferError::failed)?;
        let _transition = production
            .transition
            .try_lock()
            .map_err(|_| TransferError::failed("Đang xác nhận SKU sản xuất. Vui lòng chờ."))?;
        let pool = db.get().map_err(TransferError::failed)?;
        let _pause = lifecycle
            .pause_collection()
            .await
            .map_err(TransferError::failed)?;
        let mut connection = plc.subscribe_status();
        connection.borrow_and_update();
        ensure_drained(&plc).await.map_err(TransferError::failed)?;
        let result = transfer.reconcile(&plc).await;
        finish_production(
            &app,
            &production,
            &plc,
            &transfer,
            &pool,
            &connection,
            result,
        )
        .await
    }.await;
    let level = match &result { Ok(report) if report.outcome == Outcome::Success => "INFO", Ok(report) if report.outcome == Outcome::Unknown => "WARN", Err(error) if error.kind == Outcome::Unknown => "WARN", _ => "ERROR" };
    let detail = match &result {
        Ok(report) => format!("outcome={:?}; pc_cmd={}; plc_ack={}; act_rev={}", report.outcome, report.handshake.pc_cmd, report.handshake.plc_ack, report.handshake.act_rev),
        Err(error) => format!("outcome={:?}", error.kind),
    };
    crate::logging::Entry::new(level, "Recipe", "recipe_reconcile", &format!("Đối chiếu handshake công thức PLC: {}", if result.is_ok() && level == "INFO" { "thành công" } else { "không thành công hoặc chưa xác định" }))
        .actor(log_actor).context(crate::logging::Context { sku: Some(log_sku), ..Default::default() }).detail(detail).send();
    result
}

async fn ensure_drained(plc: &PlcHandle) -> Result<(), String> {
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
    if control.data_ready != 0
        || control.pc_read_done != 0
        || control.total_count != control.pc_read_count
    {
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

fn matches_recipe(status: &TransferStatus, recipe: &Recipe) -> bool {
    handshake_ready(status)
        && status.handshake.as_ref().is_some_and(|h| {
            h.act_sku == recipe.summary.sku && h.act_rev == recipe.summary.recipe_rev
        })
}

// Both roles share this backend-only commit. Collection remains paused until it returns.
async fn finish_production(
    app: &tauri::AppHandle,
    production: &Production,
    plc: &PlcHandle,
    transfer: &RecipeTransfer,
    pool: &sqlx::PgPool,
    connection: &tokio::sync::watch::Receiver<PlcStatus>,
    result: Result<TransferReport, TransferError>,
) -> Result<TransferReport, TransferError> {
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            if error.kind == Outcome::Unknown {
                production.uncertain(app);
            }
            return Err(error);
        }
    };
    if report.outcome == Outcome::Unknown {
        production.uncertain(app);
        return Ok(report);
    }
    if report.outcome == Outcome::Failed {
        let current = production.get();
        let unchanged = match current.mode {
            Mode::ExistingPlc => current.selection.is_some(),
            Mode::Recipe { revision } => current.selection.as_ref().is_some_and(|s| {
                s.sku == report.handshake.act_sku && revision == Some(report.handshake.act_rev)
            }),
        };
        if !unchanged {
            production.uncertain(app);
        }
        return Ok(report);
    }
    let confirm = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let recipe = store::get(pool, &report.handshake.act_sku).await?;
        super::encode::encode(&recipe)?;
        super::encode::check_result_capacity(&recipe)?;
        if recipe.summary.recipe_rev != report.handshake.act_rev {
            return Err(
                "Phiên bản công thức đã lưu thay đổi trong lúc nạp. Cần tải lại và đối chiếu PLC."
                    .to_string(),
            );
        }
        let status = transfer.status(plc).await;
        if !matches_recipe(&status, &recipe) {
            return Err("Chưa xác nhận được đúng công thức và handshake hoàn tất trên PLC.".into());
        }
        ensure_drained(plc).await?;
        if !matches_recipe(&transfer.status(plc).await, &recipe) {
            return Err("Trạng thái công thức PLC đã thay đổi trong lúc xác nhận.".into());
        }
        if connection.has_changed().unwrap_or(true) || *connection.borrow() != PlcStatus::Connected
        {
            return Err("Kết nối PLC đã thay đổi khi xác nhận SKU sản xuất.".into());
        }
        production.confirm(
            app,
            recipe.summary.customer,
            recipe.summary.sku,
            Mode::Recipe {
                revision: Some(recipe.summary.recipe_rev),
            },
            connection,
        )
    })
    .await
    .unwrap_or_else(|_| {
        Err("Hết thời gian xác nhận SKU sản xuất. Cần kiểm tra và đối chiếu lại PLC.".into())
    });
    if let Err(message) = confirm {
        production.uncertain(app);
        return Err(TransferError::unknown(message));
    }
    Ok(TransferReport {
        message: format!("{} Đã xác nhận SKU sản xuất.", report.message),
        ..report
    })
}
