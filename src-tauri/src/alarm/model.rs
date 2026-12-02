use chrono::{DateTime, Utc};
use serde::Serialize;
use crate::plc::alarm_polling::Quality;
use super::catalog::STALE_MS;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlarmRow {
    pub station: u8,
    pub state: u16,
    pub block: usize,
    pub address: u16,
    pub name: String,
    pub active: Option<bool>,
    pub first_observed_at: Option<DateTime<Utc>>,
    pub observation_gap: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockStatus {
    pub start_address: u16,
    pub count: u16,
    pub quality: Quality,
    pub reason: Option<String>,
    pub sampled_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Serialize)]
pub struct Machine { pub ready: Option<bool>, pub running: Option<bool> }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub poll_interval_ms: u64,
    pub quality: Quality,
    pub reason: Option<String>,
    pub blocks: Vec<BlockStatus>,
    pub machine: Machine,
    pub rows: Vec<AlarmRow>,
}

impl Snapshot {
    pub fn refresh_quality(&mut self) {
        for block in &mut self.blocks {
            if matches!(block.quality, Quality::Fresh | Quality::Waiting)
                && block.sampled_at.is_some_and(|at| (Utc::now() - at).num_milliseconds() > STALE_MS) {
                block.quality = Quality::Stale;
                block.reason = Some("Chưa cập nhật; giữ trạng thái cuối đã biết.".into());
            }
        }
        let worst = [Quality::Disconnected, Quality::Error, Quality::Paused, Quality::Stale, Quality::Waiting]
            .into_iter().find_map(|q| self.blocks.iter().skip(1).find(|b| b.quality == q));
        self.quality = worst.map_or(Quality::Fresh, |b| b.quality.clone());
        self.reason = worst.and_then(|b| b.reason.clone());
    }
}
