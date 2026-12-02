use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use crate::plc::alarm_polling::Quality;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Definition { pub address: u16, pub name: String }

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub start_address: Option<u16>,
    pub coil_count: u16,
    pub poll_interval_ms: u64,
    pub definitions: Vec<Definition>,
}
impl Default for Config {
    fn default() -> Self {
        Self { enabled: false, start_address: None, coil_count: 1, poll_interval_ms: 500, definitions: Vec::new() }
    }
}
impl Config {
    pub fn validate(&mut self) -> Result<(), String> {
        if !(1..=100).contains(&self.coil_count) || !(500..=60_000).contains(&self.poll_interval_ms) {
            return Err("Số Coil phải từ 1–100 và chu kỳ đọc từ 500–60.000 ms.".into());
        }
        let Some(start) = self.start_address else {
            return if !self.enabled && self.definitions.is_empty() { Ok(()) }
                else { Err("Chưa cấu hình địa chỉ bắt đầu Alarm.".into()) };
        };
        // A zero-based Modbus Coil PDU address. Device-to-PDU mapping is confirmed by the technician.
        if u32::from(start) + u32::from(self.coil_count) > 65536 {
            return Err("Vùng Coil Alarm vượt giới hạn địa chỉ PDU 0–65535.".into());
        }
        self.definitions.sort_by_key(|d| d.address);
        if self.definitions.len() != self.coil_count as usize { return Err("Cần đặt tên cho toàn bộ Coil trong vùng Alarm.".into()); }
        for (index, definition) in self.definitions.iter_mut().enumerate() {
            definition.name = definition.name.trim().to_owned();
            if u32::from(definition.address) != u32::from(start) + index as u32
                || definition.name.is_empty() || definition.name.chars().count() > 100
                || definition.name.chars().any(char::is_control) {
                return Err("Địa chỉ Coil phải liên tiếp, không trùng; tên từ 1–100 ký tự và không chứa ký tự điều khiển.".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView { pub revision: u64, pub config: Config }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlarmRow {
    pub index: usize,
    pub address: u16,
    pub name: String,
    pub value: Option<bool>,
    /// Last confirmed binary state, retained through read failures and outages.
    pub active: Option<bool>,
    pub first_observed_at: Option<DateTime<Utc>>,
    pub observation_gap: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub config_revision: u64,
    pub enabled: bool,
    pub start_address: Option<u16>,
    pub coil_count: u16,
    pub poll_interval_ms: u64,
    pub quality: Quality,
    pub reason: Option<String>,
    pub sampled_at: Option<DateTime<Utc>>,
    pub rows: Vec<AlarmRow>,
}
