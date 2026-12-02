//! Operator-facing evidence captured by the operation, never inferred by the UI.
use serde::Serialize;
use super::transfer::{Handshake, TransferStatus};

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
            registers: [("D20000", "PC_Cmd"), ("D20001", "PLC_Ack"), ("D20002", "PLC_Idle")]
                .into_iter().map(|(address, name)| RegisterEvidence {
                    address, name, value: None, expected: None, affected: false,
                }).collect(),
            evidence_label: "Trạng thái tại bước lỗi", write_range: None,
        }
    }

    pub fn handshake(mut self, h: &Handshake) -> Self {
        for (row, value) in self.registers.iter_mut().take(3).zip([h.pc_cmd, h.plc_ack, h.plc_idle]) {
            row.value = Some(value.to_string());
        }
        self
    }

    pub fn highlight(mut self, names: &[&str]) -> Self {
        for row in &mut self.registers {
            row.affected = row.value.is_some() && names.contains(&row.name);
        }
        self
    }

    pub fn confirmation(mut self) -> Self {
        self.title = "Chưa xác nhận được SKU".into();
        self
    }

    pub fn collection() -> Self {
        Self::new("collection_not_drained", "Chưa xác minh được dữ liệu đo và ACK đã hoàn tất; chưa ghi Recipe.",
            "Kiểm tra chu kỳ thu thập dữ liệu và Nhật ký trước khi xác nhận lại SKU.")
    }

    pub fn read() -> Self {
        Self::new("handshake_read", "Không đọc được phản hồi handshake PLC.",
            "Kiểm tra kết nối và D20000–D20019; chưa đủ bằng chứng xác nhận kết quả thao tác.")
    }

    pub fn blocked(status: &TransferStatus) -> Self {
        let Some(h) = status.handshake.as_ref().filter(|_| status.read_error.is_none() && !status.busy) else {
            return Self::new("handshake_unavailable", "Chưa đọc được handshake để xác nhận điều kiện thao tác.",
                "Kiểm tra kết nối PLC và vùng D20000–D20019; xem Nhật ký để biết chi tiết.");
        };
        if h.pc_cmd == 0 && h.plc_ack == 0 && h.plc_idle == 1 {
            return Self::new("pending_reconcile", "Lần nạp trước chưa được đối chiếu xong.",
                "Backend sẽ đối chiếu handshake khi chu kỳ dữ liệu đo đã hoàn tất.").handshake(h);
        }
        Self::not_ready(h)
    }

    pub fn not_ready(h: &Handshake) -> Self {
        let mut names = Vec::new();
        if h.pc_cmd != 0 { names.push("PC_Cmd"); }
        if h.plc_ack != 0 { names.push("PLC_Ack"); }
        if h.plc_idle != 1 { names.push("PLC_Idle"); }
        let (code, message, guidance) = if h.plc_idle == 0 {
            ("machine_not_idle", "Máy chưa dừng (PLC_Idle=0); chưa gửi yêu cầu áp dụng.",
                "Kiểm tra D20002 (PLC_Idle) và trạng thái máy.")
        } else if h.plc_idle != 1 {
            ("idle_invalid", "PLC_Idle không hợp lệ; chưa xác nhận máy cho phép đổi công thức.",
                "Kiểm tra D20002 (PLC_Idle) và trạng thái máy.")
        } else {
            ("handshake_not_ready", "Handshake chưa sẵn sàng cho thao tác mới.",
                "Kiểm tra D20000 (PC_Cmd), D20001 (PLC_Ack); backend sẽ đối chiếu khi đủ điều kiện.")
        };
        Self::new(code, message, guidance).handshake(h).highlight(&names)
    }

    pub fn mismatch(h: &Handshake, sku: &str, rev: i32) -> Self {
        let mut failure = Self::new("identity_mismatch", "ActSKU hoặc ActRev không khớp công thức yêu cầu.",
            "Kiểm tra D20004–D20015 và công thức trong PLC; chưa xác nhận SKU sản xuất.").handshake(h);
        for (address, name, value, expected) in [
            ("D20004–D20013", "ActSKU", h.act_sku.clone(), sku.to_owned()),
            ("D20014–D20015", "ActRev", h.act_rev.to_string(), rev.to_string()),
        ] {
            let affected = value != expected;
            failure.registers.push(RegisterEvidence { address, name, value: Some(value), expected: Some(expected), affected });
        }
        failure
    }

    pub fn verification(status: &TransferStatus, sku: &str, rev: i32) -> Self {
        match &status.handshake {
            Some(h) if status.read_error.is_none() && !status.busy
                && (h.act_sku != sku || h.act_rev != rev) => Self::mismatch(h, sku, rev),
            _ => Self::blocked(status),
        }
    }

    pub fn log(&self, detail: &str) {
        crate::logging::Entry::new("ERROR", "Recipe", "recipe_operation_failed", &self.message)
            .detail(format!("reason={}; evidence={}; detail={detail}", self.code,
                serde_json::to_string(self).unwrap_or_default())).send();
    }
}
