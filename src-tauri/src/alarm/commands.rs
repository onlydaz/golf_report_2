use tauri::{Manager, State};
use crate::{auth::{Auth, Role}, db::DbPool, shutdown::Shutdown, plc::PlcHandle};
use super::{Alarm, model::{Config, ConfigView, Snapshot}};

#[tauri::command]
pub async fn alarm_snapshot(app: tauri::AppHandle, auth: State<'_, Auth>, db: State<'_, DbPool>, alarm: State<'_, Alarm>,
    plc: State<'_, PlcHandle>, lifecycle: State<'_, Shutdown>) -> Result<Snapshot, String> {
    let _access = auth.require(&db, Role::Operator).await?;
    alarm.connection(&app, &plc.status(), *lifecycle.pause.borrow());
    Ok(alarm.snapshot())
}

#[tauri::command]
pub async fn alarm_config_get(auth: State<'_, Auth>, db: State<'_, DbPool>, alarm: State<'_, Alarm>) -> Result<ConfigView, String> {
    let _access = auth.require(&db, Role::Admin).await?;
    Ok(alarm.config())
}

#[tauri::command]
pub async fn alarm_config_save(app: tauri::AppHandle, auth: State<'_, Auth>, db: State<'_, DbPool>, alarm: State<'_, Alarm>,
    lifecycle: State<'_, Shutdown>, config: Config, expected_revision: u64) -> Result<ConfigView, String> {
    let access = auth.require(&db, Role::Admin).await?;
    let _operation = lifecycle.operation()?;
    let result = alarm.save(&app, config, expected_revision, access.log_actor()).await;
    if result.is_ok() {
        alarm.connection(&app, &app.state::<PlcHandle>().status(), *lifecycle.pause.borrow());
    } else {
        crate::logging::Entry::new("ERROR", "Alarm", "alarm_config_save_failed", "Không lưu được cấu hình Alarm").actor(access.log_actor()).send();
    }
    result
}
