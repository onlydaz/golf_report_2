//! Alarm business state. No Modbus calls, timers or worker queues live here.
pub mod catalog;
pub mod commands;
pub mod model;

use std::sync::Mutex;
use tauri::Emitter;
use crate::{logging, plc::{alarm_polling::{AlarmPolling, PollingSnapshot, Quality}, PlcStatus}};
use model::{AlarmRow, BlockStatus, Machine, Snapshot};

struct State {
    snapshot: Snapshot,
    polling_sequence: u64,
    sample_sequences: [u64; catalog::BLOCKS.len()],
    unavailable: bool,
}

pub struct Alarm {
    pub polling: AlarmPolling,
    state: Mutex<State>,
}

impl Alarm {
    pub fn new() -> Self {
        let polling = AlarmPolling::new();
        let raw = polling.snapshot();
        let rows = catalog::DEFINITIONS.iter().map(|d| AlarmRow {
            station: d.station, state: d.state, block: d.block(), address: d.address(), name: d.name.into(),
            active: None, first_observed_at: None, observation_gap: true,
        }).collect();
        let mut snapshot = Snapshot { revision: 0,
            poll_interval_ms: catalog::PERIOD_MS, quality: Quality::Waiting, reason: None,
            blocks: Self::blocks(&raw), machine: Machine { ready: None, running: None }, rows };
        snapshot.refresh_quality();
        Self { polling, state: Mutex::new(State {
            snapshot, polling_sequence: raw.sequence, sample_sequences: [0; catalog::BLOCKS.len()], unavailable: false,
        }) }
    }

    fn blocks(raw: &PollingSnapshot) -> Vec<BlockStatus> {
        raw.blocks.iter().zip(catalog::BLOCKS).map(|(b, range)| BlockStatus {
            start_address: range.start, count: range.count, quality: b.quality.clone(),
            reason: b.reason.clone(), sampled_at: b.sampled_at,
        }).collect()
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.state.lock().unwrap().snapshot.clone();
        snapshot.refresh_quality();
        snapshot
    }

    // Consume retained samples even when a later status callback overtakes a read callback.
    fn apply(state: &mut State, raw: PollingSnapshot) {
        for (index, block) in raw.blocks.iter().enumerate() {
            let range = catalog::BLOCKS[index];
            if block.sample_sequence > state.sample_sequences[index]
                && block.samples.len() == usize::from(range.count) {
                if index == 0 {
                    state.snapshot.machine.ready = Some(block.samples[0]);
                    state.snapshot.machine.running = Some(block.samples[1]);
                } else {
                    for row in state.snapshot.rows.iter_mut().filter(|r| r.block == index) {
                        let active = block.samples[usize::from(row.address - range.start)];
                        row.observation_gap |= block.observation_gap;
                        if active && row.active != Some(true) {
                            row.first_observed_at = block.sampled_at;
                            Self::transition(row, active, "alarm_activated",
                                if row.active.is_none() { "Phát hiện cảnh báo đang hoạt động" } else { "Cảnh báo được kích hoạt" });
                        } else if !active && row.active == Some(true) {
                            Self::transition(row, active, "alarm_cleared", "Cảnh báo đã kết thúc");
                            row.first_observed_at = None;
                        }
                        row.active = Some(active);
                        row.observation_gap = false;
                    }
                }
                state.sample_sequences[index] = block.sample_sequence;
            }
            if block.quality != Quality::Fresh {
                for row in state.snapshot.rows.iter_mut().filter(|r| r.block == index) { row.observation_gap = true; }
            }
        }
        state.polling_sequence = raw.sequence;
        state.snapshot.blocks = Self::blocks(&raw);
        state.snapshot.refresh_quality();
    }

    pub fn receive(&self, app: &tauri::AppHandle, raw: PollingSnapshot) {
        let mut state = self.state.lock().unwrap();
        if raw.sequence <= state.polling_sequence { return; }
        Self::apply(&mut state, raw);
        let unavailable = matches!(state.snapshot.quality, Quality::Disconnected | Quality::Paused | Quality::Error | Quality::Stale);
        if unavailable && !state.unavailable {
            logging::Entry::new("INFO", "Alarm", "alarm_monitor_unavailable", "Chưa cập nhật đủ dữ liệu cảnh báo; giữ trạng thái cuối đã biết").send();
            state.unavailable = true;
        } else if state.snapshot.quality == Quality::Fresh && state.unavailable {
            logging::Entry::new("INFO", "Alarm", "alarm_monitor_recovered", "Đã nhận lại dữ liệu giám sát Alarm").send();
            state.unavailable = false;
        }
        state.snapshot.revision += 1;
        let _ = app.emit("alarm://snapshot", &state.snapshot);
    }

    fn transition(row: &AlarmRow, active: bool, event: &str, message: &str) {
        logging::Entry::new("INFO", "Alarm", event, &format!("{} — {} · M{}: {}{}",
            catalog::station_name(row.station), row.name, row.address, message,
            if row.observation_gap { " (sau khoảng chưa quan sát)" } else { "" }))
            .context(logging::Context { alarm: Some(logging::AlarmContext {
                address: row.address, name: row.name.clone(), coil_state: Some(active),
                station: Some(row.station), state: Some(row.state), m_address: Some(row.address),
                first_observed_at: row.first_observed_at, observation_gap: row.observation_gap,
                ..Default::default()
            }), ..Default::default() }).send();
    }

    pub fn connection(&self, app: &tauri::AppHandle, status: &PlcStatus, paused: bool) {
        let (quality, reason) = if *status != PlcStatus::Connected {
            (Quality::Disconnected, "PLC chưa kết nối; giữ trạng thái cuối đã biết.")
        } else if paused {
            (Quality::Paused, "Tạm hoãn cập nhật trong thao tác Recipe/SKU hoặc chuẩn bị thoát.")
        } else {
            let current = self.polling.snapshot();
            if !current.blocks.iter().any(|b| matches!(b.quality, Quality::Disconnected | Quality::Paused)) { return; }
            (Quality::Waiting, "Đang chờ mẫu mới để xác nhận trạng thái.")
        };
        if let Some(raw) = self.polling.mark(quality, Some(reason.into())) { self.receive(app, raw); }
    }

    pub fn collection_stopped(&self, app: &tauri::AppHandle) {
        if let Some(raw) = self.polling.mark(Quality::Error, Some("Tác vụ thu thập PLC đã dừng; không còn cập nhật trạng thái máy và Alarm.".into())) {
            self.receive(app, raw);
        }
    }
}
