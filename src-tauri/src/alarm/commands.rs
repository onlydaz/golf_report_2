use tauri::State;
use crate::{auth::{Auth, Role}, db::DbPool, shutdown::Shutdown, plc::PlcHandle};
use super::{Alarm, model::Snapshot};

#[tauri::command]
pub async fn alarm_snapshot(app: tauri::AppHandle, auth: State<'_, Auth>, db: State<'_, DbPool>, alarm: State<'_, Alarm>,
    plc: State<'_, PlcHandle>, lifecycle: State<'_, Shutdown>) -> Result<Snapshot, String> {
    let _access = auth.require(&db, Role::Operator).await?;
    alarm.connection(&app, &plc.status(), *lifecycle.pause.borrow());
    Ok(alarm.snapshot())
}
