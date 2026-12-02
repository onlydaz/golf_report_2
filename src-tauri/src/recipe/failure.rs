//! Operator-facing evidence captured by the operation, never inferred by the UI.
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterEvidence {
    address: &'static str,
    name: &'static str,
    value: Option<String>,
    expected: Option<String>,
    affected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub code: &'static str,
    pub title: String,
    pub message: String,
    pub guidance: String,
    pub registers: Vec<RegisterEvidence>,
    pub evidence_label: &'static str,
    pub write_range: Option<String>,
}

impl Failure {
    pub fn new(code: &'static str, message: impl Into<String>, guidance: impl Into<String>) -> Self {
        Self {
            code, title: "Nạp công thức chưa thành công".into(), message: message.into(), guidance: guidance.into(),
            registers: Vec::new(), evidence_label: "Trạng thái tại bước lỗi", write_range: None,
        }
    }

    pub fn machine(running: Option<bool>) -> Self {
        let mut failure = match running {
            Some(true) => Self::new("machine_running", "Máy đang chạy. Vui lòng dừng máy trước khi thực hiện.",
                "Dừng máy trước khi xác nhận SKU hoặc nạp Recipe."),
            _ => Self::new("machine_read", "Không đọc được trạng thái M401 hợp lệ; thao tác đã bị chặn.",
                "Kiểm tra kết nối PLC và M401 trước khi thực hiện lại."),
        };
        failure.registers.push(RegisterEvidence {
            address: "M401", name: "Machine_Running", value: running.map(|v| u8::from(v).to_string()),
            expected: Some("0".into()), affected: true,
        });
        failure
    }

    pub fn confirmation(mut self) -> Self {
        self.title = "Chưa xác nhận được SKU".into();
        self
    }

    pub fn collection() -> Self {
        Self::new("collection_not_drained", "Chưa xác minh được dữ liệu đo và ACK đã hoàn tất; chưa thể xác nhận SKU.",
            "Kiểm tra chu kỳ thu thập dữ liệu và Nhật ký trước khi xác nhận lại SKU.")
    }

    pub fn log(&self, detail: &str) {
        crate::logging::Entry::new("ERROR", "Recipe", "recipe_operation_failed", &self.message)
            .detail(format!("reason={}; evidence={}; detail={detail}", self.code,
                serde_json::to_string(self).unwrap_or_default())).send();
    }
}
