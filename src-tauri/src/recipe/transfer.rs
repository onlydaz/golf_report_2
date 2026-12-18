//! Direct Recipe writes through the existing PLC actor; no handshake or retries.
use super::{encode, failure::Failure, model::Recipe};
use crate::plc::{PlcHandle, PlcStatus};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

const MACHINE_RUNNING: u16 = 401; // AS200 M401 = FC01 PDU 401.
const FC16_PROTOCOL_MAX: u16 = 123;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)] // Ignore obsolete commissioned/confirmation_reference in installed configs.
pub struct TransferConfig {
    pub max_write_words: Option<u16>,
}

impl TransferConfig {
    fn chunk_words(&self) -> Result<usize, TransferError> {
        match self.max_write_words {
            Some(n) if (1..=FC16_PROTOCOL_MAX).contains(&n) => Ok(n as usize),
            _ => Err(TransferError::failed("Giới hạn ghi FC16 chưa hợp lệ (max_write_words phải từ 1 đến 123).")
                .evidence(Failure::new("write_limit", "Chưa có giới hạn ghi Recipe hợp lệ; chưa ghi PLC.",
                    "Kiểm tra cấu hình max_write_words."))),
        }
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
        let message = message.into();
        Self {
            kind: Outcome::Failed,
            failure: Failure::new("precondition", &message,
                "Kiểm tra điều kiện thao tác và Nhật ký trước khi thử lại."),
            message,
        }
    }

    pub fn evidence(mut self, failure: Failure) -> Self {
        self.failure = failure;
        self
    }

    pub fn after_write(mut self, range: String) -> Self {
        self.kind = Outcome::Unknown;
        self.failure.write_range = Some(range);
        self.failure.guidance = format!(
            "{} Recipe có thể đã được ghi một phần hoặc toàn bộ; SKU chưa được xác nhận. Không tự động nạp lại. Kiểm tra PLC trước khi thực hiện lại.",
            self.failure.guidance);
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReport {
    pub outcome: Outcome,
    pub message: String,
    pub failure: Option<Failure>,
}

pub fn check_connection(connection: &watch::Receiver<PlcStatus>) -> Result<(), TransferError> {
    if connection.has_changed().unwrap_or(true) || *connection.borrow() != PlcStatus::Connected {
        return Err(TransferError::failed("Kết nối PLC đã thay đổi trong thao tác SKU/Recipe."));
    }
    Ok(())
}

pub async fn ensure_stopped(
    plc: &PlcHandle,
    connection: &watch::Receiver<PlcStatus>,
) -> Result<(), TransferError> {
    check_connection(connection)?;
    let bits = plc.read_coils(MACHINE_RUNNING, 1).await.map_err(|e| {
        TransferError::failed(format!("Không đọc được M401. Chưa thể thực hiện: {e}"))
            .evidence(Failure::machine(None))
    })?;
    check_connection(connection)?;
    match bits.as_slice() {
        [false] => Ok(()),
        [true] => Err(TransferError::failed("Máy đang chạy. Vui lòng dừng máy trước khi thực hiện.")
            .evidence(Failure::machine(Some(true)))),
        _ => Err(TransferError::failed("Phản hồi M401 không hợp lệ. Chưa thể thực hiện.")
            .evidence(Failure::machine(None))),
    }
}

pub struct RecipeTransfer {
    config: TransferConfig,
}

impl RecipeTransfer {
    pub fn new(config: TransferConfig) -> Self {
        Self { config }
    }

    pub(crate) fn chunk_words(&self) -> Result<usize, TransferError> { self.config.chunk_words() }

    pub fn prepare(&self, recipe: &Recipe) -> Result<[u16; encode::WORD_COUNT], TransferError> {
        self.config.chunk_words()?;
        let words = encode::encode(recipe).map_err(TransferError::failed)?;
        Ok(words)
    }

    pub async fn apply(
        &self,
        plc: &PlcHandle,
        words: &[u16; encode::WORD_COUNT],
        connection: &watch::Receiver<PlcStatus>,
    ) -> Result<(), TransferError> {
        let chunk_words = self.config.chunk_words()?;
        let mut last_range: Option<String> = None;
        for (index, chunk) in words.chunks(chunk_words).enumerate() {
            if let Err(error) = ensure_stopped(plc, connection).await {
                return Err(match last_range {
                    Some(range) => error.after_write(range),
                    None => error,
                });
            }
            let address = encode::RECIPE_BASE + (index * chunk_words) as u16;
            let d = address - crate::plc::registers::MODBUS_OFFSET;
            let range = format!("D{d}–D{}", d + chunk.len() as u16 - 1);
            // Do not cancel queued writes with another timeout; the Actor bounds each request.
            if let Err(error) = plc.write_multiple_registers(address, chunk.to_vec()).await {
                return Err(TransferError::failed(format!("Ghi {range} thất bại: {error}"))
                    .evidence(Failure::new("recipe_write", "Không xác nhận được ghi thông số Recipe.",
                        "Kiểm tra vùng ghi, kết nối PLC và Nhật ký."))
                    .after_write(range));
            }
            check_connection(connection).map_err(|e| e.after_write(range.clone()))?;
            last_range = Some(range);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
