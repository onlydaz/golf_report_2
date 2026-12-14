//! Connection status for the UI; PLC reads and writes stay inside the backend.

use crate::{auth::Auth, db::DbPool};
use tauri::State;

use super::{PlcHandle, PlcStatus};

#[tauri::command]
pub async fn plc_status(
    auth: State<'_, Auth>,
    db: State<'_, DbPool>,
    plc: State<'_, PlcHandle>,
) -> Result<PlcStatus, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    Ok(plc.status())
}
