//! Stick record `UDT_StickData` (sheet `Cau_truc_ban_ghi`), 240 registers.
//! Offsets come from [`super::registers::record`].

use serde::Serialize;

use super::decode::{ascii, dint, int, real, word};
use super::registers::record::{self as reg, attempt, point, station, status};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    /// Actual applied load in g (current UI contract; workbook PushDist unit awaits PLC confirmation); legacy PushDist name.
    pub push_dist: f32,
    /// mm
    pub bend: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    /// 0 not measured, 1 OK, 2 NG.
    pub result: i16,
    pub attempt_count: i16,
    pub decide_attempt: i16,
    /// mm
    pub position: Option<f32>,
    pub linear_position: Option<f32>,
    pub ng_type: Option<i16>,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    /// 0 not measured, 1 OK, 2 NG.
    pub result: i16,
    pub point_count: i16,
    pub ng_point: i16,
    /// Configured load in g, displayed without scaling.
    pub load: f32,
    pub distance: Option<f32>,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordStatus {
    pub raw: u16,
    pub valid: bool,
    pub butt_checked: bool,
    pub tip_checked: bool,
    pub overall_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StickRecord {
    pub version: i16,
    pub status: RecordStatus,
    pub stick_no: i32,
    pub product_code: String,
    /// 0 none, 1 OK, 2 NG.
    pub overall_result: i16,
    pub record_seq: i32,
    pub butt: Station,
    pub tip: Station,
    /// Raw words of the record, for display/debugging.
    pub raw: Vec<u16>,
}

// Slots outside AttemptCount are PLC storage, not measurements.
fn decode_point(w: &[u16], base: u16, measured: bool) -> Point {
    let result = int(w, base + point::RESULT);
    let count = int(w, base + point::ATTEMPT_COUNT);
    let valid_count = if measured && matches!(result, 1 | 2) && (1..=4).contains(&count) { count } else { 0 };
    Point {
        result,
        attempt_count: count,
        decide_attempt: int(w, base + point::DECIDE_ATTEMPT),
        position: Some(real(w, base + point::POSITION)),
        linear_position: None,
        ng_type: None,
        attempts: (1..=valid_count as u16).map(|k| {
            let a = base + point::attempt(k);
            Attempt { push_dist: real(w, a + attempt::PUSH_DIST), bend: real(w, a + attempt::BEND) }
        }).collect(),
    }
}

fn decode_station(w: &[u16], base: u16, count: u16) -> Station {
    Station {
        result: int(w, base + station::RESULT),
        point_count: int(w, base + station::POINT_COUNT),
        ng_point: int(w, base + station::NG_POINT),
        load: real(w, base + station::LOAD),
        distance: None,
        points: (1..=count).map(|n| decode_point(w, base + station::point(n),
            (1..=4).contains(&int(w, base + station::POINT_COUNT)) && (n as i16) <= int(w, base + station::POINT_COUNT))).collect(),
    }
}

impl StickRecord {
    /// New acquisition uses the current workbook. Historical detail opts out of new fields.
    pub fn decode_current(w: &[u16]) -> Option<Self> {
        let mut record = Self::decode(w)?;
        for (i, p) in record.butt.points.iter_mut().enumerate() {
            p.linear_position = Some(real(w, reg::LINEAR_POSITIONS + 2 * i as u16));
            p.ng_type = Some(int(w, reg::NG_TYPES + i as u16));
        }
        record.tip.distance = Some(real(w, reg::BUTT_DISTANCE));
        record.tip.points[0].ng_type = Some(int(w, reg::NG_TYPES + 4));
        Some(record)
    }

    /// Decode only fields shared with historical records; never interpret old reserves.
    pub fn decode(w: &[u16]) -> Option<Self> {
        if w.len() < reg::LEN as usize {
            return None;
        }
        let st = word(w, reg::STATUS);
        Some(Self {
            version: int(w, reg::VERSION),
            status: RecordStatus {
                raw: st,
                valid: st & status::VALID != 0,
                butt_checked: st & status::BUTT_CHECKED != 0,
                tip_checked: st & status::TIP_CHECKED != 0,
                overall_ok: st & status::OVERALL_OK != 0,
            },
            stick_no: dint(w, reg::STICK_NO),
            product_code: ascii(w, reg::PRODUCT_CODE, reg::PRODUCT_CODE_LEN),
            overall_result: int(w, reg::OVERALL_RESULT),
            record_seq: dint(w, reg::RECORD_SEQ),
            butt: decode_station(w, reg::BUTT, 4),
            tip: decode_station(w, reg::TIP, 1),
            raw: w[..reg::LEN as usize].to_vec(),
        })
    }
}

