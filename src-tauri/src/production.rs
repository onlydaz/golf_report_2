//! Confirmed production SKU, persisted separately from the recipe editor's selection.
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};
use tauri::{Emitter, State};

const UNCONFIRMED: &str = "Chưa xác nhận với PLC";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub customer: String,
    pub sku: String,
}

impl Selection {
    fn validate(&self) -> Result<(), String> {
        crate::recipe::model::validate_sku(&self.sku)?;
        crate::recipe::model::validate_customer(&self.customer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mode {
    ExistingPlc,
    Recipe { revision: Option<i32> },
}

impl Default for Mode {
    fn default() -> Self {
        // Older selection files require verification against their saved recipe.
        Self::Recipe { revision: None }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedProduction {
    #[serde(flatten)]
    selection: Selection,
    #[serde(default)]
    mode: Mode,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub selection: Option<Selection>,
    pub mode: Mode,
    pub error: Option<String>,
    pub revision: u64,
    pub session_id: String,
    pub session_started_at: chrono::DateTime<chrono::Utc>,
}

pub struct Production {
    path: PathBuf,
    state: Mutex<Snapshot>,
    pub transition: tokio::sync::Mutex<()>,
    confirmation: Mutex<Option<tokio::sync::watch::Receiver<crate::plc::PlcStatus>>>,
}

impl Production {
    pub fn load(path: PathBuf) -> Self {
        let result = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<SavedProduction>(&bytes)
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    s.selection.validate()?;
                    if matches!(s.mode, Mode::Recipe { revision: Some(rev) } if rev <= 0) {
                        return Err("Phiên bản công thức đã lưu không hợp lệ.".into());
                    }
                    Ok(Some(s))
                }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        };
        if result.is_err() {
            crate::logging::Entry::new("ERROR", "SKU", "production_load_failed", "Không đọc được SKU sản xuất đã lưu").send();
        }
        let (selection, mode, error) = match result {
            Ok(s) => {
                let error = s.as_ref().map(|_| UNCONFIRMED.to_string());
                match s {
                    Some(saved) => (Some(saved.selection), saved.mode, error),
                    None => (None, Mode::default(), error),
                }
            }
            Err(e) => (
                None,
                Mode::default(),
                Some(format!("Không đọc được SKU sản xuất đã lưu: {e}")),
            ),
        };
        let started_at = chrono::Utc::now();
        Self {
            path,
            transition: tokio::sync::Mutex::new(()),
            confirmation: Mutex::new(None),
            state: Mutex::new(Snapshot {
                selection,
                mode,
                error,
                revision: 0,
                session_id: format!("{}-0", started_at.to_rfc3339()),
                session_started_at: started_at,
            }),
        }
    }

    pub fn get(&self) -> Snapshot {
        let mut snapshot = self.state.lock().unwrap().clone();
        // Collection must fail closed immediately, even before the connection event
        // task has published the disconnect to the UI.
        if snapshot.selection.is_some() && snapshot.error.is_none() {
            let valid = self
                .confirmation
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|connection| {
                    !connection.has_changed().unwrap_or(true)
                        && *connection.borrow() == crate::plc::PlcStatus::Connected
                });
            if !valid {
                snapshot.error = Some(UNCONFIRMED.into());
            }
        }
        snapshot
    }

    fn set(&self, selection: Selection, mode: Mode) -> Result<Snapshot, String> {
        selection.validate()?;
        let mut state = self.state.lock().unwrap();
        if state.selection.as_ref() == Some(&selection)
            && state.mode == mode
            && state.error.is_none()
        {
            return Ok(state.clone());
        }
        // Publish in memory only after the complete selection is persisted.
        let persist = || -> Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(self.path.parent().ok_or("Thiếu thư mục cấu hình")?)?;
            let tmp = self.path.with_extension("tmp");
            let mut file = std::fs::File::create(&tmp)?;
            use std::io::Write;
            file.write_all(&serde_json::to_vec(&SavedProduction {
                selection: selection.clone(),
                mode: mode.clone(),
            })?)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(tmp, &self.path)?;
            Ok(())
        };
        persist().inspect_err(|_| {
            crate::logging::Entry::new("ERROR", "SKU", "production_persist_failed", "Không lưu được lựa chọn SKU sản xuất")
                .context(crate::logging::Context { sku: Some(selection.sku.clone()), ..Default::default() }).send();
        }).map_err(|e| format!("Không lưu được SKU sản xuất: {e}"))?;
        let sku_changed =
            state.selection.as_ref().map(|s| s.sku.as_str()) != Some(selection.sku.as_str());
        state.selection = Some(selection);
        state.mode = mode;
        state.error = None;
        state.revision += 1;
        if sku_changed {
            state.session_started_at = chrono::Utc::now();
            // Revision also distinguishes a return to the same SKU within one app run.
            state.session_id = format!(
                "{}-{}",
                state.session_started_at.to_rfc3339(),
                state.revision
            );
        }
        Ok(state.clone())
    }

    /// Commit only after verifying the selected mode, while collection is paused.
    pub fn confirm(
        &self,
        app: &tauri::AppHandle,
        customer: String,
        sku: String,
        mode: Mode,
        connection: &tokio::sync::watch::Receiver<crate::plc::PlcStatus>,
    ) -> Result<(), String> {
        if connection.has_changed().unwrap_or(true)
            || *connection.borrow() != crate::plc::PlcStatus::Connected
        {
            return Err("Kết nối PLC đã thay đổi khi xác nhận SKU sản xuất.".into());
        }
        let snapshot = self.set(Selection { customer, sku }, mode)?;
        *self.confirmation.lock().unwrap() = Some(connection.clone());
        let _ = app.emit("production://changed", &snapshot);
        Ok(())
    }

    pub fn uncertain(&self, app: &tauri::AppHandle) {
        let snapshot = {
            let mut state = self.state.lock().unwrap();
            if state.error.is_some() {
                return;
            }
            crate::logging::Entry::new("WARN", "SKU", "production_uncertain", "SKU sản xuất cần được xác nhận lại sau thay đổi trạng thái PLC")
                .context(crate::logging::Context { sku: state.selection.as_ref().map(|s| s.sku.clone()), production_session: Some(state.session_id.clone()), ..Default::default() }).send();
            state.error = Some(UNCONFIRMED.into());
            state.revision += 1;
            state.clone()
        };
        let _ = app.emit("production://changed", snapshot);
    }
}

#[tauri::command]
pub async fn production_get(
    auth: State<'_, crate::auth::Auth>,
    db: State<'_, crate::db::DbPool>,
    state: State<'_, Production>,
) -> Result<Snapshot, String> {
    let _access = auth.require(&db, crate::auth::Role::Operator).await?;
    Ok(state.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_new_customer_names_without_relaxing_sku_validation() {
        assert!(Selection { customer: "Khách hàng mới".into(), sku: "NEW-SKU".into() }.validate().is_ok());
        assert!(Selection { customer: "Khách hàng mới".into(), sku: "SKU\0".into() }.validate().is_err());
    }

    #[test]
    fn failed_persistence_keeps_the_previous_sku_and_production_session() {
        let dir = std::env::temp_dir().join(format!(
            "golf-production-commit-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap(),
        ));
        let path = dir.join("selection.json");
        let state = Production::load(path.clone());
        state.set(
            Selection { customer: "TM".into(), sku: "MH1253R".into() },
            Mode::ExistingPlc,
        ).unwrap();
        let previous = state.get();
        // A directory at the temporary-file path forces persistence to fail before publication.
        std::fs::create_dir(path.with_extension("tmp")).unwrap();
        assert!(state.set(
            Selection { customer: "MCC".into(), sku: "MH1287S".into() },
            Mode::Recipe { revision: Some(1) },
        ).is_err());
        let current = state.get();
        assert_eq!(current.selection, previous.selection);
        assert_eq!(current.mode, previous.mode);
        assert_eq!(current.session_id, previous.session_id);
        assert_eq!(current.session_started_at, previous.session_started_at);
        assert_eq!(current.revision, previous.revision);
        std::fs::remove_dir(path.with_extension("tmp")).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn selection_survives_restart_and_snapshots_do_not_change() {
        let dir = std::env::temp_dir().join(format!("golf-production-{}", std::process::id()));
        let path = dir.join("selection.json");
        let state = Production::load(path.clone());
        assert!(state.get().selection.is_none());
        let first = Selection {
            customer: "TM".into(),
            sku: "MH1253R".into(),
        };
        state.set(first.clone(), Mode::default()).unwrap();
        let first_session = state.get();
        state.set(first.clone(), Mode::default()).unwrap();
        assert_eq!(state.get().session_id, first_session.session_id);
        assert_eq!(
            state.get().session_started_at,
            first_session.session_started_at
        );
        assert!(
            state
                .set(
                    Selection {
                        customer: " ".into(),
                        sku: "MH1253R".into()
                    },
                    Mode::default()
                )
                .is_err()
        );
        assert!(
            state
                .set(
                    Selection {
                        customer: "TM".into(),
                        sku: "".into()
                    },
                    Mode::default()
                )
                .is_err()
        );
        let captured = state.get().selection.unwrap();
        let second = Selection {
            customer: "MCC".into(),
            sku: "MH1287S".into(),
        };
        state.set(second.clone(), Mode::default()).unwrap();
        let second_session = state.get().session_id;
        assert_ne!(second_session, first_session.session_id);
        state.set(first.clone(), Mode::default()).unwrap();
        assert_ne!(state.get().session_id, first_session.session_id);
        state.set(second.clone(), Mode::default()).unwrap();
        assert_eq!(captured, first);
        assert_eq!(Production::load(path.clone()).get().selection, Some(second));
        std::fs::write(&path, b"broken").unwrap();
        assert!(Production::load(path.clone()).get().error.is_some());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
