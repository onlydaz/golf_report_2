//! Polling loop: reads the control area periodically and, when DataReady
//! goes 0 -> 1, reads and decodes record [0] of the data area, hands it to
//! `save` and then acknowledges it to the PLC:
//!   1. PC_ReadCount = previous PC_ReadCount + 1
//!   2. PC_ReadDone  = 1 (the PLC clears the record and writes it back to 0)
//!
//! The PLC is acknowledged even when saving failed (`save` reports its own errors).

use std::future::Future;
use std::time::{Duration, Instant};

use tokio::time::{interval, MissedTickBehavior};
use tokio::sync::watch;

use super::control::{read_control_area, ControlArea};
use super::record::StickRecord;
use super::registers::{control, record};
use super::{PlcError, PlcHandle, PlcStatus};
use super::alarm_polling::{AlarmPolling, PollingSnapshot, Quality};

#[derive(Debug, Clone)]
pub enum PollEvent {
    /// Timing and outcome of an existing read, with no extra PLC request.
    ReadDiagnostics { elapsed_ms: f64, failed: bool },
    /// Fresh control area, every successful poll.
    Control(ControlArea),
    /// Record [0], read after a DataReady 0 -> 1 edge.
    Record(StickRecord),
    /// A read or write failed; the loop keeps going.
    Error(PlcError),
}

/// DataReady rising edge. The first value seen (`prev == None`) never counts.
fn is_rising(prev: Option<i16>, now: i16) -> bool {
    prev == Some(0) && now == 1
}

async fn read_record0(plc: &PlcHandle) -> Result<StickRecord, PlcError> {
    let words = plc.read_holding_registers(record::start(0), record::LEN).await?;
    StickRecord::decode_current(&words).ok_or_else(|| PlcError::Exception {
        code: 0,
        message: format!("expected {} registers, got {}", record::LEN, words.len()),
    })
}

/// Write PC_ReadCount (DINT, low word first).
pub async fn write_pc_read_count(plc: &PlcHandle, value: i32) -> Result<(), PlcError> {
    let v = value as u32;
    plc.write_multiple_registers(
        control::START + control::PC_READ_COUNT,
        vec![(v & 0xFFFF) as u16, (v >> 16) as u16],
    )
    .await
}

/// Tell the PLC the record is done: PC_ReadCount = `count`, then PC_ReadDone = 1.
async fn ack(plc: &PlcHandle, count: i32) -> Result<(), PlcError> {
    write_pc_read_count(plc, count).await?;
    plc.write_single_register(control::START + control::PC_READ_DONE, 1).await
}

/// Run until the PLC actor stops.
#[cfg(test)]
pub async fn run_poller<F, Fut>(
    plc: PlcHandle,
    period: Duration,
    emit: impl FnMut(PollEvent),
    save: F,
) where
    F: FnMut(StickRecord) -> Fut,
    Fut: Future<Output = ()>,
{
    let (_keep_running, pause) = watch::channel(false);
    let (paused, _) = watch::channel(false);
    run_poller_with_shutdown(plc, period, emit, save, pause, paused).await;
}

/// Pauses only between cycles, after save and ACK (including pending ACK retries).
/// Cancelling shutdown resumes the same loop with prev_ready/pending_ack preserved.
#[cfg(test)]
pub async fn run_poller_with_shutdown<F, Fut>(
    plc: PlcHandle,
    period: Duration,
    emit: impl FnMut(PollEvent),
    save: F,
    pause: watch::Receiver<bool>,
    paused: watch::Sender<bool>,
) where
    F: FnMut(StickRecord) -> Fut,
    Fut: Future<Output = ()>,
{
    run_poller_with_alarm(plc, period, emit, save, pause, paused, None, |_| {}, None).await;
}

/// The same collection loop, with one optional read-only region at its safe boundary.
pub async fn run_poller_with_alarm<F, Fut>(
    plc: PlcHandle,
    period: Duration,
    mut emit: impl FnMut(PollEvent),
    mut save: F,
    mut pause: watch::Receiver<bool>,
    paused: watch::Sender<bool>,
    alarm: Option<AlarmPolling>,
    mut receive_alarm: impl FnMut(PollingSnapshot),
    startup_app: Option<tauri::AppHandle>,
) where
    F: FnMut(StickRecord) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut status = plc.subscribe_status();
    let mut tick = interval(period);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut prev_ready: Option<i16> = None;
    // PC_ReadCount of a record already saved whose ack write failed.
    let mut pending_ack: Option<i32> = None;
    let mut pending_log_record: Option<(i32, i32)> = None;

    loop {
        if let Some(alarm) = &alarm {
            if let Some(snapshot) = alarm.stale() { receive_alarm(snapshot); }
            if *pause.borrow() {
                if let Some(snapshot) = alarm.mark(Quality::Paused, Some("Tạm hoãn Alarm cho thao tác Recipe/SKU hoặc thoát an toàn.".into())) {
                    receive_alarm(snapshot);
                }
            }
        }
        // A production boundary must also observe PLC clearing DataReady after ACK.
        // Resuming with prev_ready=0 preserves detection of the next measurement.
        if pending_ack.is_none()
            && (prev_ready == Some(0) || (prev_ready.is_none() && plc.status() != PlcStatus::Connected))
            && *pause.borrow() {
            paused.send_replace(true);
            if pause.wait_for(|requested| !requested).await.is_err() { return; }
            paused.send_replace(false);
        }
        // Only poll while connected.
        tokio::select! {
            biased;
            result = pause.changed(), if pending_ack.is_none() => {
                if result.is_err() { return; }
                continue;
            },
            result = status.wait_for(|s| *s == PlcStatus::Connected) => {
                if result.is_err() { return; }
            }
        }
        tokio::select! {
            biased;
            result = pause.changed(), if pending_ack.is_none() => {
                if result.is_err() { return; }
                continue;
            },
            _ = tick.tick() => {}
        }

        let read_started = Instant::now();
        let result = read_control_area(&plc).await;
        emit(PollEvent::ReadDiagnostics { elapsed_ms: read_started.elapsed().as_secs_f64() * 1000.0, failed: result.is_err() });
        let ctrl = match result {
            Ok(c) => c,
            Err(PlcError::ActorStopped) => {
                crate::logging::collection_error("control_read_failed", &PlcError::ActorStopped, None);
                return;
            },
            Err(e) => {
                crate::logging::collection_error("control_read_failed", &e, None);
                if let Some(alarm) = &alarm {
                    if let Some(snapshot) = alarm.mark(Quality::Error, Some("Đang ưu tiên khôi phục đọc dữ liệu PLC.".into())) { receive_alarm(snapshot); }
                }
                emit(PollEvent::Error(e));
                continue;
            }
        };
        let now = ctrl.data_ready;
        let read_count = ctrl.pc_read_count;
        emit(PollEvent::Control(ctrl));

        // Retry only the ack; the record is already saved.
        if let Some(count) = pending_ack {
            if let Some(alarm) = &alarm {
                if let Some(snapshot) = alarm.mark(Quality::Waiting, Some("Đang ưu tiên hoàn tất ACK kết quả đo.".into())) { receive_alarm(snapshot); }
            }
            match ack(&plc, count).await {
                Ok(()) => {
                    pending_ack = None;
                    crate::logging::Entry::new("INFO", "Thu thập", "ack_recovered", "Đã xác nhận ACK sau khi thử lại")
                        .context(crate::logging::collection_context(pending_log_record)).send();
                    pending_log_record = None;
                },
                Err(PlcError::ActorStopped) => {
                    crate::logging::collection_error("ack_retry_failed", &PlcError::ActorStopped, pending_log_record);
                    return;
                },
                Err(e) => {
                    crate::logging::collection_error("ack_retry_failed", &e, pending_log_record);
                    emit(PollEvent::Error(e));
                },
            }
            prev_ready = Some(now);
            continue;
        }

        if is_rising(prev_ready, now) {
            if let Some(alarm) = &alarm {
                if let Some(snapshot) = alarm.mark(Quality::Waiting, Some("Đang ưu tiên đọc, lưu và ACK kết quả đo.".into())) { receive_alarm(snapshot); }
            }
            let read_started = Instant::now();
            let result = read_record0(&plc).await;
            emit(PollEvent::ReadDiagnostics { elapsed_ms: read_started.elapsed().as_secs_f64() * 1000.0, failed: result.is_err() });
            match result {
                Ok(r) => {
                    let log_record = Some((r.record_seq, r.stick_no));
                    emit(PollEvent::Record(r.clone()));
                    save(r).await;
                    let count = read_count.wrapping_add(1);
                    match ack(&plc, count).await {
                        Ok(()) => {}
                        Err(PlcError::ActorStopped) => {
                            crate::logging::collection_error("ack_failed", &PlcError::ActorStopped, log_record);
                            return;
                        },
                        Err(e) => {
                            crate::logging::collection_error("ack_failed", &e, log_record);
                            pending_log_record = log_record;
                            pending_ack = Some(count);
                            emit(PollEvent::Error(e));
                        }
                    }
                }
                Err(PlcError::ActorStopped) => {
                    crate::logging::collection_error("record_read_failed", &PlcError::ActorStopped, None);
                    return;
                },
                Err(e) => {
                    crate::logging::collection_error("record_read_failed", &e, None);
                    // Keep prev_ready at 0 so the next tick retries the read.
                    emit(PollEvent::Error(e));
                    continue;
                }
            }
        }
        prev_ready = Some(now);
        // Do not read Alarm between record/save/ACK, during pending ACK or before PLC clears DataReady.
        // Recipe waits for paused=true from this exact loop, so no Alarm read can interrupt its writes.
        if pending_ack.is_none() && prev_ready == Some(0) && !*pause.borrow() {
            if let Some(app) = &startup_app {
                crate::cylinder::startup_at_boundary(app, &plc).await;
            }
            if let Some(alarm) = &alarm {
                if let Some(snapshot) = alarm.read_due(&plc, &pause).await { receive_alarm(snapshot); }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_rising;

    #[test]
    fn rising_edge_only_from_zero() {
        assert!(is_rising(Some(0), 1));
        assert!(!is_rising(None, 1));
        assert!(!is_rising(Some(1), 1));
        assert!(!is_rising(Some(0), 0));
        assert!(!is_rising(Some(1), 0));
    }
}
