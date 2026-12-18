//! Shared machine settings, X212PI_Recipe_RegisterMap_V1.0.xlsx.
//! Engineering units and operational limits are not specified by the workbook.
use std::sync::Mutex;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};
use crate::{db::DbPool, plc::{PlcHandle, PlcStatus}, production::Production, shutdown::Shutdown};
use crate::recipe::{commands::ensure_drained, transfer::{check_connection, ensure_stopped, RecipeTransfer}};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Parameters {
    pub speed: [i16; 5],
    pub acc: [i16; 5],
    pub dec: [i16; 5],
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(flatten)]
    pub parameters: Parameters,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub outcome: String,
    pub message: String,
    pub write_range: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub config: Option<Config>,
    pub transfer: ApplyReport,
}
struct Progress { pending: bool, report: ApplyReport }
pub struct Cylinder(Mutex<Progress>);
impl Default for Cylinder {
    fn default() -> Self {
        Self(Mutex::new(Progress { pending: true, report: ApplyReport {
            outcome: "waiting".into(), message: "Chờ database, PLC và điều kiện máy dừng để tự nạp một lần.".into(), write_range: None,
        }}))
    }
}
impl Cylinder {
    fn finish(&self, app: &tauri::AppHandle, report: ApplyReport) {
        let mut state = self.0.lock().unwrap();
        state.pending = false;
        state.report = report.clone();
        drop(state);
        crate::logging::Entry::new(if report.outcome == "success" { "INFO" } else { "WARN" },
            "Xylanh", "cylinder_apply", &report.message).detail(&report.outcome).send();
        let _ = app.emit("cylinder://changed", ());
    }
}

async fn load(pool: &sqlx::PgPool) -> Result<Option<Config>, String> {
    let row: Option<(Vec<i16>, Vec<i16>, Vec<i16>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT speed, acc, dec, updated_at FROM cylinder_config WHERE id = 1")
        .fetch_optional(pool).await.map_err(|e| format!("Không đọc được cấu hình xylanh: {e}"))?;
    row.map(|(speed, acc, dec, updated_at)| Ok(Config { parameters: Parameters {
        speed: speed.try_into().map_err(|_| "Cấu hình tốc độ thiếu 5 xylanh.")?,
        acc: acc.try_into().map_err(|_| "Cấu hình tăng tốc thiếu 5 xylanh.")?,
        dec: dec.try_into().map_err(|_| "Cấu hình giảm tốc thiếu 5 xylanh.")?,
    }, updated_at })).transpose()
}

fn failed(message: impl Into<String>) -> ApplyReport {
    ApplyReport { outcome: "failed".into(), message: message.into(), write_range: None }
}

// Caller owns the production transition and is at the existing safe collection boundary.
async fn write_config(app: &tauri::AppHandle, plc: &PlcHandle, config: &Config, connection: &tokio::sync::watch::Receiver<PlcStatus>) -> ApplyReport {
    let transfer = app.state::<RecipeTransfer>();
    let chunk_words = match transfer.chunk_words() { Ok(n) => n, Err(e) => return failed(e.message) };
    let mut attempted: Option<String> = None;
    for (base, values) in [(20300u16, &config.parameters.speed), (20310, &config.parameters.acc), (20320, &config.parameters.dec)] {
        for (index, chunk) in values.chunks(chunk_words).enumerate() {
            let checked = ensure_stopped(plc, connection).await;
            if let Err(e) = checked {
                return match attempted {
                    None => failed(e.message),
                    Some(range) => ApplyReport { outcome: "unknown".into(), message: format!("{} Cấu hình có thể đã ghi một phần; không tự nạp lại.", e.message), write_range: Some(range) },
                };
            }
            let address = base + (index * chunk_words) as u16;
            let range = format!("D{address}–D{}", address + chunk.len() as u16 - 1);
            // Consume before sending: a missing reply does not prove that PLC did not write.
            app.state::<Cylinder>().0.lock().unwrap().pending = false;
            attempted = Some(range.clone());
            if let Err(e) = plc.write_multiple_registers(address + crate::plc::registers::MODBUS_OFFSET,
                chunk.iter().map(|v| *v as u16).collect()).await {
                return ApplyReport { outcome: "unknown".into(), message: format!("Ghi {range} không xác nhận được: {e}. Có thể đã ghi một phần; kiểm tra PLC trước khi nạp lại."), write_range: Some(range) };
            }
            if let Err(e) = check_connection(connection) {
                return ApplyReport { outcome: "unknown".into(), message: format!("{} Không tự nạp lại cấu hình xylanh.", e.message), write_range: Some(range) };
            }
        }
    }
    ApplyReport { outcome: "success".into(), message: "Đã ghi cấu hình xylanh đã lưu xuống ba vùng PLC.".into(), write_range: None }
}

#[tauri::command]
pub async fn cylinder_get(auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>, state: State<'_, Cylinder>) -> Result<Snapshot, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let config = load(&db.get()?).await?;
    let transfer = state.0.lock().unwrap().report.clone();
    Ok(Snapshot { config, transfer })
}

#[tauri::command]
pub async fn cylinder_save(app: tauri::AppHandle, auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>,
    production: State<'_, Production>, lifecycle: State<'_, Shutdown>, parameters: Parameters) -> Result<Config, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    let _transition = production.transition.try_lock().map_err(|_| "Đang có thao tác PLC. Vui lòng chờ.")?;
    // i16 checks representation only, not machine travel/speed limits. No defaults are inferred.
    let updated_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO cylinder_config (id, speed, acc, dec) VALUES (1, $1, $2, $3)
         ON CONFLICT (id) DO UPDATE SET speed = EXCLUDED.speed, acc = EXCLUDED.acc, dec = EXCLUDED.dec,
         updated_at = clock_timestamp() RETURNING updated_at")
        .bind(parameters.speed.to_vec()).bind(parameters.acc.to_vec()).bind(parameters.dec.to_vec())
        .fetch_one(&db.get()?).await.map_err(|e| format!("Không lưu được cấu hình xylanh: {e}"))?;
    crate::logging::Entry::new("INFO", "Xylanh", "cylinder_save", "Đã lưu cấu hình xylanh")
        .actor(_access.log_actor()).send();
    let _ = app.emit("cylinder://changed", ());
    Ok(Config { parameters, updated_at })
}

#[tauri::command]
pub async fn cylinder_apply(app: tauri::AppHandle, auth: State<'_, crate::auth::Auth>, db: State<'_, DbPool>,
    production: State<'_, Production>, plc: State<'_, PlcHandle>, lifecycle: State<'_, Shutdown>,
    state: State<'_, Cylinder>, updated_at: DateTime<Utc>) -> Result<ApplyReport, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    let _transition = production.transition.try_lock().map_err(|_| "Đang có thao tác PLC. Vui lòng chờ.")?;
    let config = load(&db.get()?).await?.ok_or("Chưa lưu cấu hình xylanh.")?;
    if config.updated_at != updated_at { return Err("Cấu hình đã thay đổi. Hãy tải lại trước khi nạp.".into()); }
    let mut connection = plc.subscribe_status(); connection.borrow_and_update();
    ensure_stopped(&plc, &connection).await.map_err(|e| e.message)?;
    let _pause = lifecycle.pause_collection().await?;
    ensure_drained(&plc).await?;
    let report = write_config(&app, &plc, &config, &connection).await;
    state.finish(&app, report.clone());
    Ok(report)
}

/// Called by the existing poller only after its read/save/ACK cycle is drained.
/// Never waits for pause_collection here: that would wait on this same poller.
pub async fn startup_at_boundary(app: &tauri::AppHandle, plc: &PlcHandle) {
    let state = app.state::<Cylinder>();
    if !state.0.lock().unwrap().pending || plc.status() != PlcStatus::Connected { return; }
    let Ok(pool) = app.state::<DbPool>().get() else { return; };
    let production = app.state::<Production>();
    let Ok(_transition) = production.transition.try_lock() else { return; };
    let lifecycle = app.state::<Shutdown>();
    let Ok(_operation) = lifecycle.operation() else { return; };
    if lifecycle.ensure_saved().is_err() { return; }
    let mut connection = plc.subscribe_status(); connection.borrow_and_update();
    if ensure_stopped(plc, &connection).await.is_err() { return; }
    // Manual apply may have consumed the request before this lock was acquired.
    if !state.0.lock().unwrap().pending { return; }
    let config = match load(&pool).await {
        Err(_) => return, // A DB read failure is not permission to write defaults.
        Ok(None) => { state.finish(app, ApplyReport { outcome: "not_configured".into(), message: "Chưa có cấu hình xylanh đã lưu; không tự ghi PLC.".into(), write_range: None }); return; }
        Ok(Some(config)) => config,
    };
    if let Err(error) = app.state::<RecipeTransfer>().chunk_words() { state.finish(app, failed(error.message)); return; }
    if ensure_drained(plc).await.is_err() { return; }
    let report = write_config(app, plc, &config, &connection).await;
    // Pre-write machine/connection failures keep waiting; write failures never retry.
    if report.outcome == "failed" && state.0.lock().unwrap().pending { return; }
    state.finish(app, report);
}
