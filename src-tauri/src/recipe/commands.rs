use super::failure::Failure;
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
) -> Result<Snapshot, TransferError> {
    let log_sku = sku.clone();
    let mut log_actor = "Người vận hành".to_owned();
    let mut recipe_operation = false;
    let result: Result<Snapshot, TransferError> = async {
        let _access = auth.require(&db, crate::auth::Role::Operator).await.map_err(TransferError::failed)?;
        let _session = auth.hold_session().await;
        log_actor = _session.log_actor();
        let _operation = lifecycle.operation().map_err(TransferError::failed)?;
        let _transition = production
            .transition
            .try_lock()
            .map_err(|_| TransferError::failed("Đang xử lý SKU hoặc công thức. Vui lòng chờ."))?;
        transfer.ensure_shutdown_safe().map_err(|message| TransferError::failed(message).evidence(Failure::new(
            "pending_operation", "Thao tác công thức trước chưa hoàn tất; chưa ghi Recipe mới.",
            "Backend sẽ đối chiếu handshake khi đủ điều kiện; kiểm tra trạng thái máy nếu chưa hoàn tất.")))?;
        let pool = db.get().map_err(TransferError::failed)?;
        let recipe = store::get(&pool, &sku).await.map_err(TransferError::failed)?;
        recipe_operation = recipe.summary.configured;
        if recipe.summary.customer != customer {
            return Err(TransferError::failed("Mã hàng không thuộc khách hàng đã chọn."));
        }
        let mode = selection_mode(&recipe).map_err(TransferError::failed)?;
        let _pause = lifecycle.pause_collection().await.map_err(TransferError::failed)?;
        let mut connection = plc.subscribe_status();
        let connection_state = connection.borrow_and_update().clone();
        if connection_state != PlcStatus::Connected {
            return Err(TransferError::failed("PLC chưa kết nối.").evidence(Failure::new(
                "not_connected", "PLC chưa kết nối; chưa ghi Recipe.", "Kiểm tra kết nối PLC trước khi xác nhận lại SKU.")));
        }
        let status = transfer.status(&plc).await;
        invalidate_unknown_production(&app, &production, &status);
        verify_handshake(&status).map_err(|reason| TransferError::failed(
            format!("{reason}; {}", status.failure_detail())).evidence(Failure::blocked(&status)))?;
        ensure_drained(&plc).await.map_err(|reason| TransferError::failed(reason).evidence(Failure::collection()))?;
        // Do not commit from a status read taken before the data/ACK checks.
        let status = transfer.status(&plc).await;
        invalidate_unknown_production(&app, &production, &status);
        verify_handshake(&status).map_err(|reason| TransferError::failed(
            format!("{reason}; {}", status.failure_detail())).evidence(Failure::blocked(&status)))?;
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
            .await?;
            // A completed transfer can still report a PLC rejection or an uncertain result.
            if report.outcome != Outcome::Success {
                let error = if report.outcome == Outcome::Unknown {
                    TransferError::unknown(report.message)
                } else { TransferError::failed(report.message) };
                return Err(if let Some(failure) = report.failure { error.evidence(failure) } else { error });
            }
            return Ok(production.get());
        }
        production.confirm(&app, customer, sku, mode, &connection).map_err(TransferError::failed)?;
        Ok(production.get())
    }.await;
    let level = if result.is_ok() { "INFO" } else { "ERROR" };
    crate::logging::Entry::new(level, "SKU", "production_confirm", &format!("Xác nhận hoặc chuyển SKU sản xuất: {}", if result.is_ok() { "thành công" } else { "không thành công" }))
        .actor(log_actor).context(crate::logging::Context {
            sku: Some(log_sku), production_session: result.as_ref().ok().map(|snapshot| snapshot.session_id.clone()),
            ..Default::default()
        }).detail(if result.is_ok() { "success" } else { "failed" }).send();
    result.map_err(|mut error| {
        if !recipe_operation { error.failure = error.failure.confirmation(); }
        error.failure.log(&error.message);
        error
    })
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
        ensure_drained(&plc).await.map_err(|reason| TransferError::failed(reason).evidence(Failure::collection()))?;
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
    if let Err(error) = &result { error.failure.log(&error.message); }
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
    // Reuse the existing status request and actor; never resend Recipe or PC_Cmd=1.
    let Ok(_transition) = production.transition.try_lock() else {
        return Ok(transfer.status(&plc).await);
    };
    let mut connection = plc.subscribe_status();
    connection.borrow_and_update();
    let mut status = transfer.status(&plc).await;
    let can_reconcile = status.needs_reconcile && status.commissioned && !status.busy
        && status.read_error.is_none()
        && status.handshake.as_ref().is_some_and(|h| h.pc_cmd == 0
            || (h.pc_cmd == 1 && (h.plc_ack == 1 || h.plc_ack >= 10)));
    if can_reconcile {
        invalidate_unknown_production(&app, &production, &status);
        // Preserve the manual workflow's collection boundary and connection checks.
        // This also handles a failed first SKU selection (selection is still None).
        if let Ok(_operation) = lifecycle.operation() {
            if let Ok(_pause) = lifecycle.pause_collection().await {
                if ensure_drained(&plc).await.is_ok()
                    && !connection.has_changed().unwrap_or(true)
                    && *connection.borrow() == PlcStatus::Connected
                {
                    match transfer.reconcile(&plc).await {
                        Ok(report) => {
                            crate::logging::Entry::new("INFO", "Recipe", "recipe_auto_reconciled", "Backend đã đối chiếu và hoàn tất handshake công thức")
                                .detail(format!("outcome={:?}; pc_cmd={}; plc_ack={}; act_sku={}; act_rev={}",
                                    report.outcome, report.handshake.pc_cmd, report.handshake.plc_ack,
                                    report.handshake.act_sku, report.handshake.act_rev)).send();
                            // Completing the handshake does not confirm the requested SKU.
                            // The operator may now make a new explicit confirmation.
                        },
                        Err(error) => { error.failure.log(&error.message); },
                    }
                }
            }
        }
        status = transfer.status(&plc).await;
    }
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
    // ExistingPlc has no verifiable SKU/revision identity. Completing a pending
    // Recipe handshake must not silently confirm the previous manual selection.
    if matches!(mode, Mode::ExistingPlc) {
        return Ok(status);
    }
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
    let mut confirmation_failure = Failure::new("production_confirmation", "Recipe chưa được xác nhận cho phiên sản xuất.",
        "Kiểm tra công thức đã lưu và Nhật ký trước khi xác nhận lại SKU.");
    let confirm = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let recipe = store::get(pool, &report.handshake.act_sku).await?;
        super::encode::encode(&recipe)?;
        super::encode::check_result_capacity(&recipe)?;
        if recipe.summary.recipe_rev != report.handshake.act_rev {
            confirmation_failure = Failure::mismatch(&report.handshake, &recipe.summary.sku, recipe.summary.recipe_rev);
            return Err(
                "Phiên bản công thức đã lưu thay đổi trong lúc nạp. Cần tải lại và đối chiếu PLC."
                    .to_string(),
            );
        }
        let status = transfer.status(plc).await;
        if !matches_recipe(&status, &recipe) {
            confirmation_failure = Failure::verification(&status, &recipe.summary.sku, recipe.summary.recipe_rev);
            return Err("Chưa xác nhận được đúng công thức và handshake hoàn tất trên PLC.".into());
        }
        ensure_drained(plc).await?;
        let final_status = transfer.status(plc).await;
        if !matches_recipe(&final_status, &recipe) {
            confirmation_failure = Failure::verification(&final_status, &recipe.summary.sku, recipe.summary.recipe_rev);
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
        confirmation_failure = Failure::new("confirmation_timeout", "Hết thời gian xác nhận SKU sau khi xử lý Recipe.",
            "Kiểm tra kết nối PLC, database và Nhật ký; chưa xác nhận SKU sản xuất.");
        Err("Hết thời gian xác nhận SKU sản xuất. Cần kiểm tra và đối chiếu lại PLC.".into())
    });
    if let Err(message) = confirm {
        production.uncertain(app);
        return Err(TransferError::unknown(message).evidence(confirmation_failure));
    }
    Ok(TransferReport {
        message: format!("{} Đã xác nhận SKU sản xuất.", report.message),
        ..report
    })
}
