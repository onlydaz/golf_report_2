//! One serialized recipe handshake through the existing PlcHandle.
//! No retries of writes, no background worker, no connection owned here.
use super::{
    encode::{self, RECIPE_BASE},
    model::Recipe,
};
use crate::plc::{PlcError, PlcHandle, PlcStatus};
use super::failure::Failure;
use serde::{Deserialize, Serialize};
use std::{future::Future, time::Duration};
use tokio::{
    sync::{Mutex, watch},
    time::{Instant, sleep, timeout, timeout_at},
};

const HANDSHAKE_BASE: u16 = 20000 + crate::plc::registers::MODBUS_OFFSET;
const HANDSHAKE_WORDS: u16 = 20;
const ACK_TIMEOUT: Duration = Duration::from_secs(3); // Workbook: Bat tay D20000, step 4.
const POLL_DELAY: Duration = Duration::from_millis(100);
// Modbus Application Protocol V1.1b3 §6.12, NOT an AS200 device limit:
// https://www.modbus.org/docs/Modbus_Application_Protocol_V1_1b3.pdf
const FC16_PROTOCOL_MAX: u16 = 123;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TransferConfig {
    pub commissioned: bool,
    pub max_write_words: Option<u16>,
    /// Technician's acceptance record covering travel/load limits, write limit and safe Ladder handshake.
    pub confirmation_reference: String,
}

impl TransferConfig {
    fn check_commissioning(&self) -> Result<(), String> {
        if !self.commissioned || self.confirmation_reference.trim().is_empty() {
            return Err("Nạp PLC đang khóa: chưa có xác nhận kỹ thuật về hành trình, tải tối đa, giới hạn ghi Modbus và Ladder handshake an toàn.".into());
        }
        Ok(())
    }

    fn chunk_words(&self) -> Result<usize, String> {
        match self.max_write_words {
            Some(n) if (1..=FC16_PROTOCOL_MAX).contains(&n) => Ok(n as usize),
            _ => Err("Chưa có giới hạn ghi FC16 được xác nhận cho máy (max_write_words phải từ 1 đến 123).".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handshake {
    pub pc_cmd: u16,
    pub plc_ack: u16,
    pub plc_idle: u16,
    pub act_sku: String,
    pub act_rev: i32,
}

impl Handshake {
    fn decode(words: &[u16]) -> Result<Self, String> {
        if words.len() != HANDSHAKE_WORDS as usize {
            return Err("PLC trả sai kích thước vùng handshake.".into());
        }
        // Same low-byte-first ASCII as ProductCode; do not trim whitespace when verifying identity.
        let bytes: Vec<u8> = words[4..14].iter().flat_map(|w| w.to_le_bytes()).collect();
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        if !bytes[..end].is_ascii() || bytes[end..].iter().any(|b| *b != 0) {
            return Err("ActSKU không đúng chuỗi ASCII đệm 0 theo mapping.".into());
        }
        Ok(Self {
            pc_cmd: words[0],
            plc_ack: words[1],
            plc_idle: words[2],
            act_sku: String::from_utf8(bytes[..end].to_vec()).unwrap(),
            act_rev: (u32::from(words[14]) | (u32::from(words[15]) << 16)) as i32,
        })
    }
    fn ready(&self) -> bool {
        self.pc_cmd == 0 && self.plc_ack == 0 && self.plc_idle == 1
    }
    fn matches(&self, expected: &Expected) -> bool {
        self.act_sku == expected.sku && self.act_rev == expected.rev
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferError {
    pub kind: Outcome,
    pub message: String,
    pub failure: Failure,
}
impl TransferError {
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            kind: Outcome::Failed,
            message: message.into(),
            failure: Failure::new("precondition", "Chưa đủ điều kiện nạp công thức; chưa xác nhận SKU.", "Kiểm tra cấu hình, công thức đã lưu và Nhật ký; liên hệ kỹ thuật nếu cần."),
        }
    }
    pub fn unknown(message: impl Into<String>) -> Self {
        Self {
            kind: Outcome::Unknown,
            message: format!(
                "Chưa xác định kết quả nạp. {} Không tự động nạp lại; hãy đối chiếu trạng thái PLC.",
                message.into()
            ),
            failure: Failure::new("unknown", "Chưa xác định kết quả thao tác công thức.", "Kiểm tra kết nối PLC và Nhật ký; backend sẽ đối chiếu handshake, không tự nạp lại."),
        }
    }

    pub fn evidence(mut self, failure: Failure) -> Self {
        failure.log(&self.message);
        self.failure = failure;
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReport {
    pub outcome: Outcome,
    pub message: String,
    pub handshake: Handshake,
    pub failure: Option<Failure>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferStatus {
    pub handshake: Option<Handshake>,
    pub busy: bool,
    pub needs_reconcile: bool,
    pub commissioned: bool,
    pub max_write_words: Option<u16>,
    pub confirmation_reference: String,
    pub blocked_reason: Option<String>,
    pub read_error: Option<String>,
}

impl TransferStatus {
    pub(super) fn failure_detail(&self) -> String {
        let values = match &self.handshake {
            Some(h) => format!("PC_Cmd={}; PLC_Ack={}; PLC_Idle={}", h.pc_cmd, h.plc_ack, h.plc_idle),
            None => "PC_Cmd=unavailable; PLC_Ack=unavailable; PLC_Idle=unavailable".into(),
        };
        format!(
            "FC03; PC_Cmd=D20000(modbus={}); PLC_Ack=D20001(modbus={}); PLC_Idle=D20002(modbus={}); {values}; busy={}; needs_reconcile={}; read_error={}",
            HANDSHAKE_BASE, HANDSHAKE_BASE + 1, HANDSHAKE_BASE + 2,
            self.busy, self.needs_reconcile, self.read_error.as_deref().unwrap_or("none")
        )
    }
}

#[derive(Clone)]
struct Expected {
    sku: String,
    rev: i32,
}

pub struct RecipeTransfer {
    config: TransferConfig,
    // Held throughout load/transfer/reconciliation. Some = unresolved attempt.
    pending: Mutex<Option<Expected>>,
}

impl RecipeTransfer {
    pub fn ensure_shutdown_safe(&self) -> Result<(), String> {
        let pending = self.pending.try_lock().map_err(|_| "Đang nạp/đối chiếu công thức PLC. Vui lòng chờ.")?;
        if pending.is_some() {
            return Err("Backend đang chờ đối chiếu handshake công thức; chưa thể bắt đầu thao tác mới.".into());
        }
        Ok(())
    }

    pub fn new(config: TransferConfig) -> Self {
        Self {
            config,
            pending: Mutex::new(None),
        }
    }

    pub async fn apply(
        &self,
        plc: &PlcHandle,
        expected_rev: i32,
        load: impl Future<Output = Result<Recipe, String>>,
    ) -> Result<TransferReport, TransferError> {
        let mut pending = self
            .pending
            .try_lock()
            .map_err(|_| TransferError::failed("Đang có thao tác công thức PLC. Vui lòng chờ."))?;
        self.config
            .check_commissioning()
            .map_err(|message| TransferError::failed(message).evidence(Failure::new("commissioning", "Chưa đủ điều kiện kỹ thuật cho phép nạp Recipe; chưa ghi PLC.", "Kiểm tra xác nhận kỹ thuật và cấu hình nạp Recipe.")))?;
        let chunk_words = self.config.chunk_words().map_err(|message| TransferError::failed(message).evidence(Failure::new("write_limit", "Chưa có giới hạn ghi Recipe hợp lệ; chưa ghi PLC.", "Kiểm tra cấu hình max_write_words đã được kỹ thuật xác nhận.")))?;
        if pending.is_some() {
            return Err(TransferError::unknown("Lần nạp trước chưa được đối chiếu."));
        }
        let mut link = Link::new(plc).map_err(TransferError::failed)?;
        let recipe = timeout(Duration::from_secs(10), load)
            .await
            .map_err(|_| {
                TransferError::failed("Hết thời gian đọc công thức từ cơ sở dữ liệu; chưa ghi PLC.")
            })?
            .map_err(TransferError::failed)?;
        if recipe.summary.recipe_rev != expected_rev {
            return Err(TransferError::failed(
                "Phiên bản trong database đã thay đổi. Hãy tải lại công thức trước khi nạp.",
            ));
        }
        let words = encode::encode(&recipe).map_err(TransferError::failed)?;
        encode::check_result_capacity(&recipe).map_err(TransferError::failed)?;
        let initial = link
            .read(Instant::now() + ACK_TIMEOUT)
            .await
            .map_err(|detail| TransferError::failed(detail).evidence(Failure::read()))?;
        if !initial.ready() {
            return Err(TransferError::failed(
                "Chưa được phép nạp: cần PLC_Idle=1, PLC_Ack=0 và PC_Cmd=0. Chưa ghi công thức.",
            ).evidence(Failure::not_ready(&initial)));
        }
        let expected = Expected {
            sku: recipe.summary.sku,
            rev: expected_rev,
        };
        if initial.matches(&expected) {
            return Ok(TransferReport {
                outcome: Outcome::Success,
                message: format!("PLC đã áp dụng {} · phiên bản {}. Đã xác nhận trạng thái hợp lệ, không ghi lại công thức.", expected.sku, expected.rev),
                handshake: initial,
                failure: None,
            });
        }
        *pending = Some(expected.clone());
        for (index, chunk) in words.chunks(chunk_words).enumerate() {
            let addr = RECIPE_BASE + (index * chunk_words) as u16;
            if let Err(e) = link.write_chunk(addr, chunk.to_vec()).await {
                let mut failure = Failure::new("recipe_write", "Không xác nhận được ghi thông số Recipe; chưa gửi yêu cầu áp dụng.",
                    "Kiểm tra vùng ghi thất bại, kết nối PLC và Nhật ký.");
                let d = addr - crate::plc::registers::MODBUS_OFFSET;
                failure.write_range = Some(format!("D{d}–D{}", d + chunk.len() as u16 - 1));
                if matches!(e, PlcError::Exception { .. }) {
                    *pending = None; // No PC_Cmd=1 sent; PLC must not apply the staging area.
                    return Err(TransferError::failed(format!(
                        "Ghi khối D{addr} thất bại: {e}. Chưa gửi yêu cầu áp dụng; không tự ghi lại."
                    )).evidence(failure));
                }
                return Err(TransferError::unknown(format!(
                    "Lỗi truyền khối D{addr}: {e}. Chưa gửi PC_Cmd=1."
                )).evidence(failure));
            }
        }
        let before_command = link
            .read(Instant::now() + ACK_TIMEOUT)
            .await
            .map_err(|detail| TransferError::unknown(detail).evidence(Failure::read()))?;
        if !before_command.ready() {
            if before_command.pc_cmd == 0 && before_command.plc_ack == 0 {
                *pending = None;
                return Err(TransferError::failed(
                    "PLC không còn cho phép đổi công thức. Chưa gửi PC_Cmd=1.",
                ).evidence(Failure::not_ready(&before_command)));
            }
            return Err(TransferError::unknown(
                "Handshake đã thay đổi trong lúc ghi dữ liệu. Chưa gửi PC_Cmd=1.",
            ).evidence(Failure::not_ready(&before_command)));
        }
        // Set pending BEFORE sending; a lost FC06 response does not prove the write failed.
        link.write_cmd(1)
            .await
            .map_err(|e| TransferError::unknown(format!("Không xác nhận được PC_Cmd=1: {e}.")).evidence(Failure::new("command_write", "Không xác nhận được lệnh yêu cầu áp dụng Recipe.", "Kiểm tra D20000 (PC_Cmd) và kết nối PLC; chưa xác định công thức đã được áp dụng.")))?;
        let ack = wait_terminal(&mut link).await?;
        let report = finish(&mut link, ack, Some(&expected)).await?;
        if report.outcome != Outcome::Unknown {
            *pending = None;
        }
        Ok(report)
    }

    /// Read-only status. Does not acknowledge or retry anything, including after reconnect.
    pub async fn status(&self, plc: &PlcHandle) -> TransferStatus {
        let commissioning = self.config.check_commissioning();
        let commissioned = commissioning.is_ok();
        let policy = commissioning.and_then(|_| self.config.chunk_words());
        let mut result = TransferStatus {
            handshake: None,
            busy: false,
            needs_reconcile: false,
            commissioned,
            max_write_words: self.config.max_write_words,
            confirmation_reference: self.config.confirmation_reference.clone(),
            blocked_reason: policy.err(),
            read_error: None,
        };
        let Ok(pending) = self.pending.try_lock() else {
            result.busy = true;
            return result;
        };
        result.needs_reconcile = pending.is_some();
        drop(pending); // Status I/O must not hold the lock used by apply/reconcile.
        let read = async {
            let mut link = Link::new(plc)?;
            link.read(Instant::now() + ACK_TIMEOUT).await
        }
        .await;
        // A writer may have started while we were reading. Do not expose its partial handshake.
        let Ok(pending) = self.pending.try_lock() else {
            result.busy = true;
            result.read_error = read.err();
            return result;
        };
        result.needs_reconcile = pending.is_some();
        match read {
            Ok(h) => {
                result.needs_reconcile |= h.pc_cmd != 0 || h.plc_ack != 0;
                result.handshake = Some(h);
            }
            Err(e) => result.read_error = Some(e),
        }
        result
    }

    /// Complete an unresolved handshake using only observed terminal evidence.
    /// Only completes a terminal handshake; never sends recipe data or PC_Cmd=1.
    pub async fn reconcile(&self, plc: &PlcHandle) -> Result<TransferReport, TransferError> {
        let mut pending = self
            .pending
            .try_lock()
            .map_err(|_| TransferError::failed("Đang có thao tác công thức PLC. Vui lòng chờ."))?;
        self.config
            .check_commissioning()
            .map_err(TransferError::failed)?;
        let mut link = Link::new(plc).map_err(TransferError::unknown)?;
        let h = link
            .read(Instant::now() + ACK_TIMEOUT)
            .await
            .map_err(TransferError::unknown)?;
        let report = if h.pc_cmd == 1 && (h.plc_ack == 1 || h.plc_ack >= 10) {
            finish(&mut link, h, pending.as_ref()).await?
        } else if h.pc_cmd == 0 {
            let final_state = if h.plc_ack == 0 {
                h
            } else {
                wait_zero(&mut link).await?
            };
            TransferReport { outcome: Outcome::Unknown,
                message: "Đã đọc lại PLC: PC_Cmd=0 và PLC_Ack=0. Không đủ bằng chứng xác nhận lần nạp trước; kiểm tra mã hàng/phiên bản đang áp dụng trước khi nạp tiếp.".into(),
                handshake: final_state, failure: None }
        } else {
            return Err(TransferError::unknown(
                "PLC chưa trả ACK kết thúc hợp lệ. Giữ nguyên PC_Cmd; cần kỹ thuật viên kiểm tra Ladder, không tự reset.",
            ));
        };
        // Observed completed handshake permits a NEW operator-confirmed request.
        // Unknown results never confirm a production selection here.
        *pending = None;
        Ok(report)
    }
}

/// A watch receiver detects even a disconnect+reconnect between two operations.
/// Never continue the same transfer on a replacement connection.
struct Link<'a> {
    plc: &'a PlcHandle,
    status: watch::Receiver<PlcStatus>,
}
impl<'a> Link<'a> {
    fn new(plc: &'a PlcHandle) -> Result<Self, String> {
        let mut status = plc.subscribe_status();
        let connection = status.borrow_and_update().clone();
        if connection != PlcStatus::Connected {
            return Err(format!("PLC chưa kết nối (kind=not_connected; state={connection:?})."));
        }
        Ok(Self { plc, status })
    }
    fn check(&self) -> Result<(), PlcError> {
        if self.status.has_changed().unwrap_or(true)
            || *self.status.borrow() != PlcStatus::Connected
        {
            crate::logging::Entry::new("WARN", "Recipe", "recipe_connection_changed", "Kết nối PLC thay đổi trong thao tác công thức").send();
            return Err(PlcError::Disconnected(
                "Kết nối đã thay đổi trong thao tác công thức".into(),
            ));
        }
        Ok(())
    }
    async fn read(&mut self, deadline: Instant) -> Result<Handshake, String> {
        self.check().map_err(|e| {
            format!("kind={}; {e}; state={:?}", e.kind(), *self.status.borrow())
        })?;
        let words = timeout_at(
            deadline,
            self.plc
                .read_holding_registers(HANDSHAKE_BASE, HANDSHAKE_WORDS),
        )
        .await
        .map_err(|_| {
            crate::logging::Entry::new("ERROR", "Recipe", "handshake_read_timeout", "Hết thời gian đọc handshake công thức")
                .detail("stage=read_handshake; timeout=3s").send();
            "kind=timeout; Hết thời gian chờ phản hồi handshake (3 giây).".to_string()
        })?
        .map_err(|e| format!("Không đọc được handshake: kind={}; {e}", e.kind()))?;
        self.check().map_err(|e| {
            format!("kind={}; {e}; state={:?}", e.kind(), *self.status.borrow())
        })?;
        Handshake::decode(&words).inspect_err(|_| {
            crate::logging::Entry::new("ERROR", "Recipe", "handshake_decode_failed", "Không giải mã được handshake công thức")
                .detail(format!("word_count={}", words.len())).send();
        }).map_err(|e| {
            format!(
                "kind=decode; {e}; raw PC_Cmd={:?}; PLC_Ack={:?}; PLC_Idle={:?}",
                words.first(), words.get(1), words.get(2)
            )
        })
    }
    async fn write_chunk(&self, addr: u16, words: Vec<u16>) -> Result<(), PlcError> {
        self.check()?;
        let result = self.plc.write_multiple_registers(addr, words).await;
        self.check()?;
        result
    }
    async fn write_cmd(&self, value: u16) -> Result<(), PlcError> {
        self.check()?;
        // Do not wrap writes in a canceling timeout: a queued request could execute later.
        // The existing Actor bounds each Modbus operation with its request_timeout.
        let result = self.plc.write_single_register(HANDSHAKE_BASE, value).await;
        self.check()?;
        result
    }
}

async fn wait_terminal(link: &mut Link<'_>) -> Result<Handshake, TransferError> {
    let deadline = Instant::now() + ACK_TIMEOUT;
    loop {
        let h = link.read(deadline).await.map_err(|detail| TransferError::unknown(detail).evidence(Failure::read()))?;
        if h.pc_cmd != 1 {
            crate::logging::Entry::new("ERROR", "Recipe", "handshake_command_changed", "PC_Cmd thay đổi ngoài trình tự nạp")
                .detail(format!("stage=wait_terminal; pc_cmd={}; plc_ack={}", h.pc_cmd, h.plc_ack)).send();
            return Err(TransferError::unknown("PC_Cmd thay đổi ngoài trình tự đang nạp.").evidence(Failure::new("command_changed", "PC_Cmd thay đổi ngoài trình tự nạp.", "Kiểm tra D20000 (PC_Cmd) và Ladder PLC.").handshake(&h).highlight(&["PC_Cmd"])));
        }
        if h.plc_ack == 1 || h.plc_ack >= 10 {
            return Ok(h);
        }
        if h.plc_ack != 0 {
            crate::logging::Entry::new("ERROR", "Recipe", "handshake_ack_invalid", "PLC trả mã ACK công thức không được định nghĩa")
                .detail(format!("stage=wait_terminal; plc_ack={}", h.plc_ack)).send();
            return Err(TransferError::unknown(format!(
                "PLC_Ack={} không được định nghĩa trong Excel.",
                h.plc_ack
            )).evidence(Failure::new("ack_invalid", "PLC trả mã ACK chưa được định nghĩa trong Register Mapping.", "Kiểm tra D20001 (PLC_Ack) và Ladder PLC.").handshake(&h).highlight(&["PLC_Ack"])));
        }
        sleep(POLL_DELAY.min(deadline.saturating_duration_since(Instant::now()))).await;
        if Instant::now() >= deadline {
            crate::logging::Entry::new("WARN", "Recipe", "handshake_terminal_timeout", "PLC chưa trả ACK kết thúc trong thời hạn")
                .detail("stage=wait_terminal; timeout=3s").send();
            return Err(TransferError::unknown("PLC chưa trả ACK kết thúc sau 3 giây.").evidence(Failure::new("ack_timeout", "PLC chưa phản hồi xác nhận công thức (3 giây).", "Kiểm tra D20001 (PLC_Ack); chưa xác định công thức đã được áp dụng.").handshake(&h).highlight(&["PLC_Ack"])));
        }
    }
}

async fn wait_zero(link: &mut Link<'_>) -> Result<Handshake, TransferError> {
    let deadline = Instant::now() + ACK_TIMEOUT;
    loop {
        let h = link.read(deadline).await.map_err(|detail| TransferError::unknown(detail).evidence(Failure::read()))?;
        if h.pc_cmd != 0 {
            crate::logging::Entry::new("ERROR", "Recipe", "handshake_reset_changed", "PC_Cmd chưa về 0 hoặc đã thay đổi ngoài thao tác")
                .detail(format!("stage=wait_zero; pc_cmd={}; plc_ack={}", h.pc_cmd, h.plc_ack)).send();
            return Err(TransferError::unknown("PC_Cmd chưa về 0 hoặc đã bị thay đổi ngoài thao tác này.").evidence(Failure::new("reset_changed", "PC_Cmd thay đổi ngoài trình tự kết thúc handshake.", "Kiểm tra D20000 (PC_Cmd) và Ladder PLC.").handshake(&h).highlight(&["PC_Cmd"])));
        }
        if h.plc_ack == 0 {
            return Ok(h);
        }
        sleep(POLL_DELAY.min(deadline.saturating_duration_since(Instant::now()))).await;
        if Instant::now() >= deadline {
            crate::logging::Entry::new("WARN", "Recipe", "handshake_reset_timeout", "PLC_Ack chưa về 0; handshake chưa hoàn tất")
                .detail(format!("stage=wait_zero; plc_ack={}; timeout=3s", h.plc_ack)).send();
            return Err(TransferError::unknown("PLC_Ack chưa về 0 sau 3 giây; handshake chưa hoàn tất.").evidence(Failure::new("reset_timeout", "PLC chưa kết thúc handshake (3 giây).", "Kiểm tra D20001 (PLC_Ack); backend sẽ tiếp tục đối chiếu khi đủ điều kiện.").handshake(&h).highlight(&["PLC_Ack"])));
        }
    }
}

async fn finish(
    link: &mut Link<'_>,
    ack: Handshake,
    expected: Option<&Expected>,
) -> Result<TransferReport, TransferError> {
    // Workbook order: observe terminal ACK and compare ActSKU/ActRev BEFORE resetting PC_Cmd.
    let matched = expected.is_some_and(|e| ack.matches(e));
    let rejection = (ack.plc_ack >= 10).then(|| ack_message(ack.plc_ack));
    if rejection.is_some() {
        crate::logging::Entry::new("ERROR", "Recipe", "recipe_rejected", "PLC từ chối công thức")
            .context(crate::logging::Context { sku: expected.map(|e| e.sku.clone()), ..Default::default() })
            .detail(format!("stage=terminal_ack; plc_ack={}; act_rev={}", ack.plc_ack, ack.act_rev)).send();
    }
    let terminal_failure = if let Some(message) = &rejection {
        let mut failure = Failure::new("plc_rejected", message.clone(), "Kiểm tra D20001 (PLC_Ack) và thông số Recipe theo mã lỗi.")
            .handshake(&ack).highlight(&["PLC_Ack"]);
        failure.evidence_label = "Trạng thái khi PLC trả lỗi";
        Some(failure)
    } else if !matched {
        expected.map(|e| {
            let mut failure = Failure::mismatch(&ack, &e.sku, e.rev);
            failure.evidence_label = "Trạng thái khi PLC trả ACK";
            failure
        })
    } else { None };
    let evidence = rejection
        .clone()
        .unwrap_or_else(|| format!("Đã đọc ACK={}", ack.plc_ack));
    link.write_cmd(0).await.map_err(|e| {
        TransferError::unknown(format!("{evidence}; không xác nhận được PC_Cmd=0: {e}")).evidence(
            terminal_failure.clone().unwrap_or_else(|| Failure::new("reset_write", "Không xác nhận được lệnh kết thúc handshake.", "Kiểm tra D20000 (PC_Cmd) và kết nối PLC; backend sẽ đối chiếu khi đủ điều kiện.")))
    })?;
    let h = wait_zero(link)
        .await
        .map_err(|e| {
            if let Some(failure) = terminal_failure.clone() { e.evidence(failure) } else { e }
        })?;
    let (outcome, message) = if let Some(message) = rejection {
        (Outcome::Failed, message)
    } else if matched && expected.is_some_and(|e| h.matches(e)) {
        (
            Outcome::Success,
            format!(
                "Đã nạp {} · phiên bản {}. PLC xác nhận đúng và handshake đã hoàn tất.",
                h.act_sku, h.act_rev
            ),
        )
    } else {
        (
            Outcome::Unknown,
            format!(
                "Handshake đã hoàn tất nhưng chưa xác nhận đúng công thức yêu cầu. PLC đang áp dụng {} · phiên bản {}. Cần đối chiếu trước khi nạp tiếp.",
                h.act_sku, h.act_rev
            ),
        )
    };
    let failure = if outcome == Outcome::Success { None } else {
        terminal_failure.or_else(|| expected.map(|e| Failure::mismatch(&h, &e.sku, e.rev)))
    };
    if let Some(failure) = &failure { failure.log(&message); }
    Ok(TransferReport {
        outcome,
        message,
        failure,
        handshake: h,
    })
}

fn ack_message(code: u16) -> String {
    let detail = match code {
        10 => "Máy đang chạy (PLC_Idle=0).".into(),
        11 => "Version hoặc RecordSize sai.".into(),
        12 => "SKU rỗng.".into(),
        21..=28 | 31..=38 => {
            let station = if code < 30 { "BUTT" } else { "TIP" };
            let detail = match code % 10 {
                1 => "Số điểm ngoài 1–10.",
                2 => "Số lần xoay ngoài 0–3.",
                3 => "Vị trí tịnh tiến ngoài hành trình.",
                4 => "Lực đè không dương, vượt tải loadcell hoặc dung sai lực đè âm.",
                5 => "Vị trí đo lực ngoài hành trình.",
                6 => "Độ cong không dương hoặc dung sai độ cong âm.",
                7 => "Vị trí đè cố định ngoài hành trình.",
                _ => "Thời gian ổn định âm.",
            };
            format!("Trạm {station}: {detail}")
        }
        _ => "Mã lỗi chưa được mô tả trong Excel; cần kỹ thuật viên kiểm tra.".into(),
    };
    format!("PLC từ chối nạp (ACK={code}): {detail}")
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
