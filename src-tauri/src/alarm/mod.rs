//! Alarm business state. No Modbus calls, timers or worker queues live here.
pub mod commands;
pub mod model;

use std::{path::PathBuf, sync::Mutex};
use tauri::Emitter;
use crate::{logging, plc::{alarm_polling::{AlarmPolling, PollingSnapshot, Quality}, PlcStatus}};
use model::{AlarmRow, Config, ConfigView, Snapshot};

struct State {
    config: Config,
    snapshot: Snapshot,
    polling_sequence: u64,
    sample_sequence: u64,
    unavailable: bool,
}

pub struct Alarm {
    path: PathBuf,
    pub polling: AlarmPolling,
    state: Mutex<State>,
    pub save_gate: tokio::sync::Mutex<()>,
}

impl Alarm {
    pub fn load(path: PathBuf) -> Self {
        let loaded = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|_| "File cấu hình Alarm không hợp lệ.")
                .and_then(|json| {
                    // Never reinterpret an old D address as an FC01 address. Keep the file untouched
                    // until Admin explicitly saves a new Coil configuration.
                    if json.get("wordCount").is_some() {
                        return Err("Cấu hình Alarm WORD cũ không dùng cho FC01. Giám sát đã tắt; Admin cần cấu hình Coil mới. File cũ chưa bị thay đổi.");
                    }
                    serde_json::from_value::<Config>(json).map_err(|_| "File cấu hình Coil Alarm không hợp lệ.")
                })
                .and_then(|mut config| config.validate().map(|_| config).map_err(|_| "Nội dung cấu hình Alarm không hợp lệ.")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(_) => Err("Không đọc được file cấu hình Alarm."),
        };
        let error = loaded.as_ref().err().map(|s| s.to_string());
        let config = loaded.unwrap_or_default();
        let polling = AlarmPolling::new();
        let raw = polling.configure(0, config.enabled, config.start_address, config.coil_count, config.poll_interval_ms);
        let snapshot = Snapshot { revision: 0, config_revision: 0, enabled: config.enabled,
            start_address: config.start_address, coil_count: config.coil_count, poll_interval_ms: config.poll_interval_ms,
            quality: if error.is_some() { Quality::Error } else { raw.quality }, reason: error.clone(),
            sampled_at: None, rows: Self::rows(&config, &[]) };
        if error.is_some() {
            logging::Entry::new("ERROR", "Alarm", "alarm_config_load_failed", "Không đọc được cấu hình Alarm; giám sát đang tắt").send();
        }
        Self { path, polling, state: Mutex::new(State { config, snapshot, polling_sequence: raw.sequence, sample_sequence: raw.sample_sequence, unavailable: false }), save_gate: tokio::sync::Mutex::new(()) }
    }

    fn rows(config: &Config, previous: &[AlarmRow]) -> Vec<AlarmRow> {
        config.definitions.iter().enumerate().map(|(index, d)| {
            let previous = previous.iter().find(|row| row.address == d.address);
            AlarmRow { index, address: d.address, name: d.name.clone(), value: previous.and_then(|r| r.value),
                active: previous.and_then(|r| r.active), first_observed_at: previous.and_then(|r| r.first_observed_at), observation_gap: true }
        }).collect()
    }

    pub fn config(&self) -> ConfigView {
        let state = self.state.lock().unwrap();
        ConfigView { revision: state.snapshot.config_revision, config: state.config.clone() }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.state.lock().unwrap().snapshot.clone();
        if snapshot.quality == Quality::Fresh
            && snapshot.sampled_at.is_some_and(|at| (chrono::Utc::now() - at).num_milliseconds() > (2 * snapshot.poll_interval_ms + 1000) as i64) {
            snapshot.quality = Quality::Stale;
            snapshot.reason = Some("Dữ liệu Alarm đã cũ; chưa xác nhận trạng thái hiện tại.".into());
        }
        snapshot
    }

    pub fn receive(&self, app: &tauri::AppHandle, raw: PollingSnapshot) {
        let mut state = self.state.lock().unwrap();
        if raw.config_revision != state.snapshot.config_revision || raw.sequence <= state.polling_sequence { return; }
        state.polling_sequence = raw.sequence;
        let valid_sample = raw.quality == Quality::Fresh;
        // A connection/pause notification may overtake the read callback on another runtime thread.
        // It carries the same latest samples: consume those once even when its quality is no longer fresh.
        if raw.sample_sequence > state.sample_sequence && raw.samples.len() == state.snapshot.rows.len() {
            for (row, &active) in state.snapshot.rows.iter_mut().zip(&raw.samples) {
                row.observation_gap |= raw.observation_gap;
                row.value = Some(active);
                if active && row.active != Some(true) {
                    row.first_observed_at = raw.sampled_at;
                    Self::transition(row, "alarm_activated", if row.active.is_none() { "Phát hiện cảnh báo đang hoạt động" } else { "Cảnh báo được kích hoạt" });
                } else if !active && row.active == Some(true) {
                    Self::transition(row, "alarm_cleared", "Cảnh báo đã kết thúc");
                    row.first_observed_at = None;
                }
                row.active = Some(active);
                row.observation_gap = false;
            }
        }
        state.sample_sequence = raw.sample_sequence;
        if !valid_sample {
            for row in &mut state.snapshot.rows { row.observation_gap = true; }
        }
        // Collection waits are not operational failures and must not flood the log.
        let unavailable = |q: &Quality| matches!(q, Quality::Disconnected | Quality::Paused | Quality::Error | Quality::Stale);
        if unavailable(&raw.quality) {
            if !state.unavailable {
                logging::Entry::new("INFO", "Alarm", "alarm_monitor_unavailable", "Giám sát Alarm chưa xác nhận được trạng thái máy")
                    .detail(format!("quality={:?}", raw.quality)).send();
            }
            state.unavailable = true;
        } else if valid_sample && state.unavailable {
            logging::Entry::new("INFO", "Alarm", "alarm_monitor_recovered", "Đã nhận lại dữ liệu giám sát Alarm").send();
            state.unavailable = false;
        }
        state.snapshot.quality = raw.quality;
        state.snapshot.reason = raw.reason;
        state.snapshot.sampled_at = raw.sampled_at;
        state.snapshot.revision += 1;
        // Emit under the short state lock to preserve order with config/status updates.
        let _ = app.emit("alarm://snapshot", &state.snapshot);
    }

    fn transition(row: &AlarmRow, event: &str, message: &str) {
        logging::Entry::new("INFO", "Alarm", event, &format!("Coil {} · {}: {}{}", row.address, row.name, message,
            if row.observation_gap { " (sau khoảng chưa quan sát)" } else { "" }))
            .context(logging::Context { alarm: Some(logging::AlarmContext { address: row.address, name: row.name.clone(),
                coil_state: row.value, first_observed_at: row.first_observed_at, observation_gap: row.observation_gap,
                ..Default::default() }), ..Default::default() }).send();
    }

    pub fn connection(&self, app: &tauri::AppHandle, status: &PlcStatus, paused: bool) {
        let (quality, reason) = if *status != PlcStatus::Connected {
            (Quality::Disconnected, "PLC chưa kết nối; giữ trạng thái Alarm cuối đã biết.")
        } else if paused {
            (Quality::Paused, "Tạm hoãn đọc Alarm trong thao tác Recipe/SKU hoặc chuẩn bị thoát.")
        } else {
            let current = self.polling.snapshot();
            if !matches!(current.quality, Quality::Disconnected | Quality::Paused) { return; }
            (Quality::Waiting, "Đang chờ mẫu mới để xác nhận trạng thái Alarm.")
        };
        if let Some(raw) = self.polling.mark(quality, Some(reason.into())) { self.receive(app, raw); }
    }

    pub fn collection_stopped(&self, app: &tauri::AppHandle) {
        if let Some(raw) = self.polling.mark(Quality::Error, Some("Tác vụ thu thập PLC đã dừng; không còn cập nhật Alarm.".into())) {
            self.receive(app, raw);
        }
    }

    pub async fn save(&self, app: &tauri::AppHandle, mut config: Config, expected_revision: u64, actor: String) -> Result<ConfigView, String> {
        let _save = self.save_gate.lock().await;
        config.validate()?;
        {
            let state = self.state.lock().unwrap();
            if expected_revision != state.snapshot.config_revision { return Err("Cấu hình Alarm đã thay đổi. Hãy tải lại trước khi lưu.".into()); }
            let mut previous = state.config.clone();
            previous.enabled = config.enabled;
            if state.config.enabled && (config.enabled || previous != config) {
                return Err("Tắt giám sát trước khi chỉnh sửa cấu hình Alarm.".into());
            }
        }
        let path = self.path.clone();
        let bytes = serde_json::to_vec_pretty(&config).map_err(|_| "Không tạo được cấu hình Alarm.")?;
        tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            let write = || -> std::io::Result<()> {
                std::fs::create_dir_all(path.parent().ok_or_else(|| std::io::Error::other("missing config directory"))?)?;
                let temporary = path.with_extension("tmp");
                use std::io::Write;
                let mut file = std::fs::File::create(&temporary)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
                drop(file);
                std::fs::rename(temporary, path)?;
                Ok(())
            };
            write().map_err(|_| "Không lưu được cấu hình Alarm. Kiểm tra quyền thư mục và dung lượng ổ đĩa.".into())
        }).await.map_err(|_| "Không hoàn tất được thao tác lưu cấu hình Alarm.".to_owned())??;
        let mut state = self.state.lock().unwrap();
        let revision = state.snapshot.config_revision + 1;
        let rows = Self::rows(&config, &state.snapshot.rows);
        let raw = self.polling.configure(revision, config.enabled, config.start_address, config.coil_count, config.poll_interval_ms);
        state.snapshot = Snapshot { revision: state.snapshot.revision + 1, config_revision: revision,
            enabled: config.enabled, start_address: config.start_address, coil_count: config.coil_count,
            poll_interval_ms: config.poll_interval_ms, quality: raw.quality, reason: None, sampled_at: raw.sampled_at, rows };
        state.polling_sequence = raw.sequence;
        state.sample_sequence = raw.sample_sequence;
        state.unavailable = false;
        // Changes of address/name are configuration events, never alarm-cleared events.
        let removed = state.config.definitions.iter().filter(|old| !config.definitions.iter().any(|d| d.address == old.address)).count();
        logging::Entry::new("INFO", "Alarm", "alarm_config_changed", "Đã lưu cấu hình giám sát Alarm")
            .actor(actor).detail(format!("revision={revision}; enabled={}; start={:?}; count={}; period_ms={}; removed={removed}",
                config.enabled, config.start_address, config.coil_count, config.poll_interval_ms)).send();
        state.config = config.clone();
        let _ = app.emit("alarm://snapshot", &state.snapshot);
        Ok(ConfigView { revision, config })
    }
}
