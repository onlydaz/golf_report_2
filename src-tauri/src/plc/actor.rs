use std::time::Duration;

use serde::Serialize;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{sleep, timeout};
use tokio_modbus::client::{tcp, Client, Context, Reader, Writer};
use tokio_modbus::{Request, Response, Slave};

use super::{PlcConfig, PlcError, PlcHandle};

/// A single Modbus operation.
#[derive(Debug, Clone)]
pub enum PlcOp {
    ReadCoils { addr: u16, count: u16 },
    ReadHoldingRegisters { addr: u16, count: u16 },
    WriteSingleRegister { addr: u16, value: u16 },
    WriteMultipleRegisters { addr: u16, values: Vec<u16> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlcValue {
    Bits(Vec<bool>),
    Words(Vec<u16>),
    Unit,
}

pub struct PlcRequest {
    pub op: PlcOp,
    pub reply: oneshot::Sender<Result<PlcValue, PlcError>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PlcStatus {
    Connecting,
    Connected,
    Disconnected { reason: String },
}

/// Outcome of executing one operation against a live connection.
enum ExecError {
    /// Modbus exception from the PLC: connection stays open.
    Exception(PlcError),
    /// Transport/protocol failure or timeout: connection must be closed.
    Disconnect(String),
}

/// Spawn the PLC actor and return a handle to talk to it.
///
/// The actor stops when every [`PlcHandle`] has been dropped.
pub fn spawn_plc_actor(cfg: PlcConfig) -> PlcHandle {
    let (tx, rx) = mpsc::channel(cfg.queue_capacity);
    let (status_tx, status_rx) = watch::channel(PlcStatus::Connecting);
    tauri::async_runtime::spawn(run(cfg, rx, status_tx));
    PlcHandle::new(tx, status_rx)
}

async fn run(
    cfg: PlcConfig,
    mut rx: mpsc::Receiver<PlcRequest>,
    status: watch::Sender<PlcStatus>,
) {
    let mut backoff = Duration::ZERO;
    loop {
        // ---- Not connected: try to (re)connect, rejecting requests meanwhile.
        let Some(mut ctx) = connect(&cfg, &mut rx, &status, backoff).await else {
            return; // all handles dropped
        };
        backoff = cfg.reconnect_min;
        // Log the actual transition here; transient retries stay in live diagnostics.
        crate::logging::Entry::new("INFO", "PLC", "plc_connected", "Kết nối PLC thành công").send();
        status.send_replace(PlcStatus::Connected);

        // ---- Connected: process requests one by one.
        let reason = loop {
            let Some(req) = rx.recv().await else {
                let _ = ctx.disconnect().await;
                return;
            };
            match execute(&mut ctx, &req.op, cfg.request_timeout).await {
                Ok(value) => {
                    let _ = req.reply.send(Ok(value));
                }
                Err(ExecError::Exception(err)) => {
                    log_request_error(&req.op, &err);
                    let _ = req.reply.send(Err(err));
                }
                Err(ExecError::Disconnect(reason)) => {
                    log_request_error(&req.op, &PlcError::Disconnected(reason.clone()));
                    let _ = req.reply.send(Err(PlcError::Disconnected(reason.clone())));
                    break reason;
                }
            }
        };

        // ---- Connection lost: close it and fail everything still buffered.
        let _ = ctx.disconnect().await;
        while let Ok(req) = rx.try_recv() {
            let _ = req.reply.send(Err(PlcError::Disconnected(reason.clone())));
        }
        crate::logging::Entry::new("WARN", "PLC", "plc_disconnected", "Mất kết nối PLC").send();
        status.send_replace(PlcStatus::Disconnected { reason });
    }
}

/// Keep trying to connect with exponential backoff. While waiting, incoming
/// requests are answered immediately with [`PlcError::NotConnected`].
/// Returns `None` if the request channel is closed.
async fn connect(
    cfg: &PlcConfig,
    rx: &mut mpsc::Receiver<PlcRequest>,
    status: &watch::Sender<PlcStatus>,
    mut backoff: Duration,
) -> Option<Context> {
    loop {
        let delay = backoff;
        let attempt = async move {
            sleep(delay).await;
            status.send_if_modified(|s| {
                if *s == PlcStatus::Connecting {
                    false
                } else {
                    *s = PlcStatus::Connecting;
                    true
                }
            });
            match timeout(cfg.connect_timeout, tcp::connect_slave(cfg.addr, Slave(cfg.slave))).await
            {
                Ok(Ok(ctx)) => Ok(ctx),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err("connect timeout".to_string()),
            }
        };
        tokio::pin!(attempt);

        let result = loop {
            tokio::select! {
                res = &mut attempt => break res,
                req = rx.recv() => match req {
                    Some(req) => { let _ = req.reply.send(Err(PlcError::NotConnected)); }
                    None => return None,
                },
            }
        };

        match result {
            Ok(mut ctx) => {
                // A TCP accept alone does not establish that a PLC is available.
                // Confirm it with the same read-only control-area request used by
                // the poller before publishing Connected to the rest of the app.
                let probe = PlcOp::ReadHoldingRegisters {
                    addr: super::registers::control::START,
                    count: super::registers::control::LEN,
                };
                match execute(&mut ctx, &probe, cfg.request_timeout).await {
                    Ok(PlcValue::Words(words))
                        if super::control::ControlArea::decode(&words).is_some() => return Some(ctx),
                    Ok(_) => {
                        let _ = ctx.disconnect().await;
                        crate::logging::Entry::new("WARN", "PLC", "plc_connect_failed", "Kết nối PLC thất bại; sẽ thử lại")
                            .detail("invalid_control_response").send();
                        status.send_replace(PlcStatus::Disconnected { reason: "invalid PLC control response".into() });
                    }
                    Err(ExecError::Exception(err)) => {
                        let _ = ctx.disconnect().await;
                        crate::logging::Entry::new("WARN", "PLC", "plc_connect_failed", "Kết nối PLC thất bại; sẽ thử lại")
                            .detail(format!("control_probe_failed: {}", err.kind())).send();
                        status.send_replace(PlcStatus::Disconnected { reason: err.to_string() });
                    }
                    Err(ExecError::Disconnect(reason)) => {
                        let _ = ctx.disconnect().await;
                        crate::logging::Entry::new("WARN", "PLC", "plc_connect_failed", "Kết nối PLC thất bại; sẽ thử lại")
                            .detail("control_probe_failed").send();
                        status.send_replace(PlcStatus::Disconnected { reason });
                    }
                }
                backoff = (backoff * 2).clamp(cfg.reconnect_min, cfg.reconnect_max);
            }
            Err(reason) => {
                crate::logging::Entry::new("WARN", "PLC", "plc_connect_failed", "Kết nối PLC thất bại; sẽ thử lại")
                    .detail(if reason == "connect timeout" { "connect_timeout" } else { "connect_error" }).send();
                status.send_replace(PlcStatus::Disconnected { reason });
                backoff = (backoff * 2).clamp(cfg.reconnect_min, cfg.reconnect_max);
            }
        }
    }
}

fn log_request_error(op: &PlcOp, error: &PlcError) {
    let addr = match op {
        PlcOp::ReadCoils { addr, .. } | PlcOp::ReadHoldingRegisters { addr, .. }
        | PlcOp::WriteSingleRegister { addr, .. }
        | PlcOp::WriteMultipleRegisters { addr, .. } => *addr,
    };
    let reading = matches!(op, PlcOp::ReadCoils { .. } | PlcOp::ReadHoldingRegisters { .. });
    let timeout = matches!(error, PlcError::Disconnected(reason) if reason == "request timeout");
    let code = match error { PlcError::Exception { code, .. } => Some(*code), _ => None };
    crate::logging::Entry::new("ERROR", "PLC", if reading { "plc_read_failed" } else { "plc_write_failed" },
        if reading { "Đọc PLC thất bại" } else { "Ghi PLC thất bại" })
        .detail(format!("address={addr}; kind={}; exception={code:?}; timeout={timeout}", error.kind())).send();
}

async fn execute(ctx: &mut Context, op: &PlcOp, req_timeout: Duration) -> Result<PlcValue, ExecError> {
    let fut = async {
        Ok::<_, tokio_modbus::Error>(match op {
            PlcOp::ReadCoils { addr, count } => {
                // Reader::read_coils in tokio-modbus 0.17 debug-asserts on short replies
                // and truncates padding. Validate the decoded byte count before truncating
                // so a malformed response is an error in both debug and release builds.
                match ctx.call(Request::ReadCoils(*addr, *count)).await? {
                    Ok(Response::ReadCoils(mut coils)) => {
                        let requested = usize::from(*count);
                        let padded = requested.div_ceil(8) * 8;
                        if coils.len() != padded {
                            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                                "FC01 response has an unexpected coil byte count").into());
                        }
                        coils.truncate(requested);
                        Ok(PlcValue::Bits(coils))
                    }
                    Err(code) => Err(code),
                    Ok(_) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                        "unexpected FC01 response").into()),
                }
            }
            PlcOp::ReadHoldingRegisters { addr, count } => {
                ctx.read_holding_registers(*addr, *count).await?.map(PlcValue::Words)
            }
            PlcOp::WriteSingleRegister { addr, value } => {
                ctx.write_single_register(*addr, *value).await?.map(|()| PlcValue::Unit)
            }
            PlcOp::WriteMultipleRegisters { addr, values } => {
                ctx.write_multiple_registers(*addr, values).await?.map(|()| PlcValue::Unit)
            }
        })
    };

    match timeout(req_timeout, fut).await {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(Ok(Err(code))) => Err(ExecError::Exception(code.into())),
        // Transport errors (EOF, reset, broken pipe) and protocol errors
        // (mismatched headers => stream out of sync) both require a fresh connection.
        Ok(Err(err)) => Err(ExecError::Disconnect(err.to_string())),
        // A late response would desync the next transaction, so drop the connection.
        Err(_) => Err(ExecError::Disconnect("request timeout".to_string())),
    }
}
