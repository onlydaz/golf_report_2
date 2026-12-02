//! Read-only sampling, driven exclusively by the existing collection poller.
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::watch;
use super::{PlcHandle, PlcStatus};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality { Unconfigured, Disabled, Waiting, Fresh, Disconnected, Paused, Error, Stale }

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollingSnapshot {
    pub sequence: u64,
    pub sample_sequence: u64,
    pub observation_gap: bool,
    pub config_revision: u64,
    pub start_address: Option<u16>,
    pub count: u16,
    pub period_ms: u64,
    pub attempted_at: Option<DateTime<Utc>>,
    pub sampled_at: Option<DateTime<Utc>>,
    pub quality: Quality,
    pub reason: Option<String>,
    pub samples: Vec<bool>,
}

struct Sampling {
    snapshot: PollingSnapshot,
    enabled: bool,
    due: Instant,
    last_success: Option<Instant>,
    connection: Option<watch::Receiver<PlcStatus>>,
}

#[derive(Clone)]
pub struct AlarmPolling(Arc<Mutex<Sampling>>);

impl AlarmPolling {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Sampling {
            snapshot: PollingSnapshot { sequence: 0, sample_sequence: 0, observation_gap: true, config_revision: 0, start_address: None,
                count: 0, period_ms: 500, attempted_at: None, sampled_at: None,
                quality: Quality::Unconfigured, reason: None, samples: Vec::new() },
            enabled: false, due: Instant::now(), last_success: None, connection: None,
        })))
    }

    pub fn configure(&self, revision: u64, enabled: bool, start: Option<u16>, count: u16, period_ms: u64) -> PollingSnapshot {
        let mut state = self.0.lock().unwrap();
        let same_range = state.snapshot.start_address == start && state.snapshot.count == count;
        if !same_range {
            state.snapshot.samples.clear();
            state.snapshot.sampled_at = None;
            state.last_success = None;
        }
        state.enabled = enabled;
        state.due = Instant::now();
        state.snapshot.config_revision = revision;
        state.snapshot.start_address = start;
        state.snapshot.count = count;
        state.snapshot.period_ms = period_ms;
        state.snapshot.quality = if start.is_none() { Quality::Unconfigured }
            else if enabled { Quality::Waiting } else { Quality::Disabled };
        state.snapshot.reason = None;
        state.snapshot.sequence += 1;
        state.snapshot.clone()
    }

    pub fn snapshot(&self) -> PollingSnapshot { self.0.lock().unwrap().snapshot.clone() }

    pub fn mark(&self, quality: Quality, reason: Option<String>) -> Option<PollingSnapshot> {
        let mut state = self.0.lock().unwrap();
        if !state.enabled || (state.snapshot.quality == quality && state.snapshot.reason == reason) { return None; }
        // Resuming/disconnecting must not postpone the next eligible sample.
        state.due = Instant::now();
        state.snapshot.quality = quality;
        state.snapshot.reason = reason;
        state.snapshot.sequence += 1;
        Some(state.snapshot.clone())
    }

    pub fn stale(&self) -> Option<PollingSnapshot> {
        let is_stale = {
            let state = self.0.lock().unwrap();
            state.enabled && matches!(state.snapshot.quality, Quality::Fresh | Quality::Waiting)
                && state.last_success.is_some_and(|at| at.elapsed() > Duration::from_millis(2 * state.snapshot.period_ms + 1000))
        };
        if is_stale { self.mark(Quality::Stale, Some("Chưa nhận được mẫu Alarm mới trong thời hạn cập nhật.".into())) } else { None }
    }

    pub async fn read_due(&self, plc: &PlcHandle, pause: &watch::Receiver<bool>) -> Option<PollingSnapshot> {
        let (revision, start, count, due, period_ms) = {
            let state = self.0.lock().unwrap();
            if !state.enabled || Instant::now() < state.due { return None; }
            (state.snapshot.config_revision, state.snapshot.start_address?, state.snapshot.count, state.due, state.snapshot.period_ms)
        };
        // Recipe waits for this same poller to acknowledge pause. Never detach/cancel this read.
        if *pause.borrow() || plc.status() != PlcStatus::Connected { return None; }
        let (connection, connection_gap) = {
            let mut state = self.0.lock().unwrap();
            // Preserve the watch version across reads: a fast disconnect+reconnect is still a gap,
            // even if the status-forwarding task only sees the latest Connected value.
            let status = state.connection.get_or_insert_with(|| plc.subscribe_status());
            let changed = status.has_changed().unwrap_or(true);
            status.borrow_and_update();
            (status.clone(), changed)
        };
        let attempted_at = Utc::now();
        let requested_at = Instant::now();
        // Config stores the zero-based FC01 PDU address, NOT a D register/device number.
        // Delta AS Hardware and Operation Manual, appendix B.1: e.g. M0 is 0x0000,
        // SM0 is 0x4000; no D MODBUS_OFFSET or one-based reference conversion here.
        let result = plc.read_coils(start, count).await;
        let mut state = self.0.lock().unwrap();
        if !state.enabled || state.snapshot.config_revision != revision { return None; }
        // Keep the configured cadence despite small collection latency jitter; skip missed slots.
        let elapsed_ms = requested_at.saturating_duration_since(due).as_millis();
        state.due = requested_at + Duration::from_millis(period_ms - (elapsed_ms % u128::from(period_ms)) as u64);
        state.snapshot.attempted_at = Some(attempted_at);
        let connection_changed = connection.has_changed().unwrap_or(true) || plc.status() != PlcStatus::Connected;
        match result {
            // tokio-modbus 0.17 Reader::read_coils truncates decoded byte padding to count.
            // Never pad a short response with false or apply a partial sample.
            Ok(coils) if !connection_changed && coils.len() == count as usize => {
                state.snapshot.samples = coils;
                state.snapshot.quality = Quality::Fresh;
                state.snapshot.reason = None;
                state.snapshot.sampled_at = Some(Utc::now());
                state.snapshot.sample_sequence += 1;
                state.snapshot.observation_gap = connection_gap;
                state.last_success = Some(Instant::now());
            }
            _ => {
                state.snapshot.quality = if connection_changed { Quality::Disconnected } else { Quality::Error };
                state.snapshot.reason = Some(if connection_changed { "Kết nối PLC thay đổi trong lúc đọc Alarm." }
                    else { "Không đọc được đủ số Coil Alarm. Kiểm tra mapping FC01 và nhật ký PLC." }.into());
            }
        }
        state.snapshot.sequence += 1;
        Some(state.snapshot.clone())
    }
}
