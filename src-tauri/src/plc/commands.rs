//! Authorized PLC diagnostics. Raw writes are not exposed over IPC; recipes use the validated M401-gated flow.

use crate::{auth::Auth, db::DbPool};
use tauri::State;

use super::control::{ControlArea, read_control_area};
use super::{PlcHandle, PlcStatus, write_pc_read_count};

#[tauri::command]
pub async fn plc_status(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
) -> Result<PlcStatus, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    Ok(plc.status())
}

#[tauri::command]
pub async fn plc_read_coils(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    addr: u16,
    count: u16,
) -> Result<Vec<bool>, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    plc.read_coils(addr, count).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn plc_read_discrete_inputs(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    addr: u16,
    count: u16,
) -> Result<Vec<bool>, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    plc.read_discrete_inputs(addr, count)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn plc_read_holding_registers(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    addr: u16,
    count: u16,
) -> Result<Vec<u16>, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    plc.read_holding_registers(addr, count)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn plc_read_input_registers(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    addr: u16,
    count: u16,
) -> Result<Vec<u16>, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    plc.read_input_registers(addr, count)
        .await
        .map_err(|e| e.to_string())
}

/// Read and decode the control area D25000..D25019.
#[tauri::command]
pub async fn plc_read_control_area(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
) -> Result<ControlArea, String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    read_control_area(&plc).await.map_err(|e| e.to_string())
}

/// Reset PC_ReadCount (D25008..D25009) to 0.
#[tauri::command]
pub async fn plc_reset_read_count(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
    production: State<'_, crate::production::Production>,
    lifecycle: State<'_, crate::shutdown::Shutdown>,
) -> Result<(), String> {
    let _access = auth.require(&db, crate::auth::Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    let _transition = production
        .transition
        .try_lock()
        .map_err(|_| "Đang xử lý SKU hoặc công thức. Vui lòng chờ.")?;
    write_pc_read_count(&plc, 0)
        .await
        .map_err(|e| e.to_string())
}
