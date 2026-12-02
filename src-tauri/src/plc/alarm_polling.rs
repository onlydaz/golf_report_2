//! Read-only sampling driven exclusively by the existing collection poller.
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::watch;
use crate::alarm::catalog::{BLOCKS, SLOT_MS, STALE_MS};
use super::{PlcHandle, PlcStatus};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality { Waiting, Fresh, Disconnected, Paused, Error, Stale }

#[derive(Clone, Debug)]
pub struct BlockSnapshot {
    pub sample_sequence: u64,
    pub observation_gap: bool,
    pub sampled_at: Option<DateTime<Utc>>,
    pub quality: Quality,
    pub reason: Option<String>,
    pub samples: Vec<bool>,
}

#[derive(Clone, Debug)]
pub struct PollingSnapshot {
    pub sequence: u64,
    pub blocks: Vec<BlockSnapshot>,
}

struct Sampling {
    snapshot: PollingSnapshot,
    next_block: usize,
    due: Instant,
    connection: Option<watch::Receiver<PlcStatus>>,
}

#[derive(Clone)]
pub struct AlarmPolling(Arc<Mutex<Sampling>>);

impl AlarmPolling {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Sampling {
            snapshot: PollingSnapshot { sequence: 0, blocks: BLOCKS.iter().map(|_| BlockSnapshot {
                sample_sequence: 0, observation_gap: true, sampled_at: None,
                quality: Quality::Waiting, reason: None, samples: Vec::new(),
            }).collect() },
            next_block: 0, due: Instant::now(), connection: None,
        })))
    }

    pub fn snapshot(&self) -> PollingSnapshot { self.0.lock().unwrap().snapshot.clone() }

    pub fn mark(&self, quality: Quality, reason: Option<String>) -> Option<PollingSnapshot> {
        let mut state = self.0.lock().unwrap();
        let mut changed = false;
        for block in &mut state.snapshot.blocks {
            if block.quality == quality && block.reason == reason { continue; }
            block.quality = quality.clone();
            block.reason = reason.clone();
            block.observation_gap = true;
            changed = true;
        }
        if !changed { return None; }
        state.snapshot.sequence += 1;
        Some(state.snapshot.clone())
    }

    pub fn stale(&self) -> Option<PollingSnapshot> {
        let mut state = self.0.lock().unwrap();
        let mut changed = false;
        for block in &mut state.snapshot.blocks {
            if matches!(block.quality, Quality::Fresh | Quality::Waiting)
                && block.sampled_at.is_some_and(|at| (Utc::now() - at).num_milliseconds() > STALE_MS) {
                block.quality = Quality::Stale;
                block.reason = Some("Chưa nhận được mẫu mới; giữ trạng thái cuối đã biết.".into());
                block.observation_gap = true;
                changed = true;
            }
        }
        if !changed { return None; }
        state.snapshot.sequence += 1;
        Some(state.snapshot.clone())
    }

    pub async fn read_due(&self, plc: &PlcHandle, pause: &watch::Receiver<bool>) -> Option<PollingSnapshot> {
        if *pause.borrow() || plc.status() != PlcStatus::Connected { return None; }
        let (index, connection) = {
            let mut state = self.0.lock().unwrap();
            if Instant::now() < state.due { return None; }
            let index = state.next_block;
            state.next_block = (index + 1) % BLOCKS.len();
            let requested_at = Instant::now();
            let elapsed_ms = requested_at.saturating_duration_since(state.due).as_millis();
            state.due = requested_at + Duration::from_millis(SLOT_MS - (elapsed_ms % u128::from(SLOT_MS)) as u64);
            let status = state.connection.get_or_insert_with(|| plc.subscribe_status());
            let changed = status.has_changed().unwrap_or(true);
            status.borrow_and_update();
            let connection = status.clone();
            // A fast disconnect/reconnect is a gap for every region, not just this request.
            if changed {
                for block in &mut state.snapshot.blocks {
                    block.observation_gap = true;
                    block.quality = Quality::Waiting;
                    block.reason = Some("Chờ mẫu mới sau khi kết nối PLC thay đổi.".into());
                }
            }
            (index, connection)
        };
        let range = BLOCKS[index];
        // One FC01 only, at the existing safe collection boundary. Never detach/cancel it.
        let result = plc.read_coils(range.start, range.count).await;
        let mut state = self.0.lock().unwrap();
        let connection_changed = connection.has_changed().unwrap_or(true) || plc.status() != PlcStatus::Connected;
        let block = &mut state.snapshot.blocks[index];
        match result {
            Ok(coils) if !connection_changed && coils.len() == usize::from(range.count) => {
                block.samples = coils;
                block.sampled_at = Some(Utc::now());
                block.sample_sequence += 1;
                block.quality = Quality::Fresh;
                block.reason = None;
            }
            _ => {
                block.quality = if connection_changed { Quality::Disconnected } else { Quality::Error };
                block.reason = Some(if connection_changed { "Kết nối PLC thay đổi trong lúc đọc." }
                    else { "Không đọc được đủ bit FC01; giữ trạng thái cuối đã biết." }.into());
                block.observation_gap = true;
            }
        }
        state.snapshot.sequence += 1;
        let snapshot = state.snapshot.clone();
        // The consumer retains its own gap flag until it consumes a successful sample.
        if state.snapshot.blocks[index].quality == Quality::Fresh {
            state.snapshot.blocks[index].observation_gap = false;
        }
        Some(snapshot)
    }
}
