//! Fixed AS200 FC01 mapping from X212PI_State_Matrix_Process.xlsx.
//! Delta AS manual B.1: M0..M8191 = PDU 0x0000..0x1FFF (not DVP offsets).
pub const SLOT_MS: u64 = 500;
pub const PERIOD_MS: u64 = SLOT_MS * BLOCKS.len() as u64;
pub const STALE_MS: i64 = (2 * PERIOD_MS + 1000) as i64;

#[derive(Clone, Copy)]
pub struct Block { pub start: u16, pub count: u16 }

pub const BLOCKS: [Block; 7] = [
    Block { start: 400, count: 2 },
    Block { start: 5010, count: 111 },
    Block { start: 5200, count: 201 },
    Block { start: 5500, count: 81 },
    Block { start: 6010, count: 111 },
    Block { start: 6500, count: 81 },
    Block { start: 7000, count: 101 },
];

pub struct Definition { pub station: u8, pub state: u16, pub name: &'static str }
impl Definition {
    pub fn address(&self) -> u16 {
        (match self.station { 2 => 5000, 3 => 6000, 5 => 7000, _ => unreachable!() }) + self.state
    }
    pub fn block(&self) -> usize {
        let address = self.address();
        BLOCKS.iter().position(|b| address >= b.start && address - b.start < b.count)
            .expect("catalog address must belong to a read block")
    }
}

// Pending PLC confirmation (not operational alarms):
// BUTT: 10,15,70,120,200,300,380,543,560,999; TIP: 10,30,60,560,999;
// Gripper: 0,50,70,999. State 999 is error handling, not a separate alarm bit.
// BUTT 200/300: Pos5 vs condition [1]; 380: PointIdx 1 vs 2..4;
// 543: JXC91_3 vs HMI JXC91_1; 560: waiting vs failed pickup.
// Gripper ErrCode 5011 has no confirmed M mapping; do not invent M7011.
pub const DEFINITIONS: &[Definition] = &[
    Definition { station: 2, state: 20, name: "Kẹp gậy thất bại" },
    Definition { station: 2, state: 25, name: "Đẩy cụm kẹp vào thất bại" },
    Definition { station: 2, state: 30, name: "Hạ cụm kẹp thất bại" },
    Definition { station: 2, state: 40, name: "Tịnh tiến JXC91_3 đến điểm 1 thất bại" },
    Definition { station: 2, state: 60, name: "Ép cố định JXC91_1 đến vị trí 1 thất bại" },
    Definition { station: 2, state: 80, name: "Nâng cụm kẹp thất bại" },
    Definition { station: 2, state: 90, name: "Rút cụm kẹp ra thất bại" },
    Definition { station: 2, state: 95, name: "Chưa hoàn tất lấy khoảng cách mốc trước khi đo" },
    Definition { station: 2, state: 96, name: "Đưa xi lanh lực đến điểm kiểm tra hiện tại thất bại" },
    Definition { station: 2, state: 97, name: "Cảm biến lực chưa sẵn sàng sau khi đặt về 0" },
    Definition { station: 2, state: 100, name: "Chưa hoàn tất bước đẩy xi lanh đạt lực đo" },
    Definition { station: 2, state: 110, name: "Chưa nhận được kết quả đo khoảng cách" },
    Definition { station: 2, state: 230, name: "Nhả ép JXC91_1 về vị trí 5 thất bại" },
    Definition { station: 2, state: 250, name: "Tịnh tiến JXC91_3 đến điểm kiểm tra hiện tại thất bại" },
    Definition { station: 2, state: 270, name: "Ép cố định JXC91_1 tại điểm kiểm tra hiện tại thất bại" },
    Definition { station: 2, state: 310, name: "Đẩy cụm kẹp vào thất bại" },
    Definition { station: 2, state: 320, name: "Hạ cụm kẹp thất bại" },
    Definition { station: 2, state: 330, name: "Nhả ép JXC91_1 về vị trí 5 thất bại" },
    Definition { station: 2, state: 340, name: "Xoay gậy 90° thất bại" },
    Definition { station: 2, state: 350, name: "Nhả kẹp ở góc 90° thất bại" },
    Definition { station: 2, state: 360, name: "Đưa cơ cấu xoay về 0° thất bại" },
    Definition { station: 2, state: 370, name: "Kẹp lại gậy thất bại" },
    Definition { station: 2, state: 390, name: "Nâng cụm kẹp thất bại" },
    Definition { station: 2, state: 400, name: "Rút cụm kẹp ra thất bại" },
    Definition { station: 2, state: 500, name: "Rút xi lanh lực về vị trí 0 thất bại" },
    Definition { station: 2, state: 530, name: "Nhả ép JXC91_1 về vị trí 0 thất bại" },
    Definition { station: 2, state: 535, name: "Tịnh tiến JXC91_3 về vị trí 5 thất bại" },
    Definition { station: 2, state: 540, name: "Đẩy cụm kẹp vào thất bại" },
    Definition { station: 2, state: 541, name: "Hạ cụm kẹp thất bại" },
    Definition { station: 2, state: 542, name: "Đưa xi lanh quẹt mực ra thất bại" },
    Definition { station: 2, state: 544, name: "Rút xi lanh quẹt mực vào thất bại" },
    Definition { station: 2, state: 545, name: "Nhả kẹp thất bại" },
    Definition { station: 2, state: 550, name: "Tịnh tiến JXC91_3 về vị trí gốc thất bại" },
    Definition { station: 2, state: 570, name: "Nâng cụm kẹp sau khi lấy gậy thất bại" },
    Definition { station: 2, state: 580, name: "Rút cụm kẹp sau khi lấy gậy thất bại" },
    Definition { station: 3, state: 20, name: "Đẩy cụm kẹp vào thất bại" },
    Definition { station: 3, state: 40, name: "Ép cố định đến vị trí 1 thất bại" },
    Definition { station: 3, state: 50, name: "Đẩy bệ đỡ vào thất bại" },
    Definition { station: 3, state: 70, name: "Nâng cụm kẹp thất bại" },
    Definition { station: 3, state: 80, name: "Rút cụm kẹp ra thất bại" },
    Definition { station: 3, state: 90, name: "Đưa cụm kiểm tra lực ra vị trí kiểm tra thất bại" },
    Definition { station: 3, state: 95, name: "Chưa hoàn tất lấy khoảng cách mốc trước khi đo" },
    Definition { station: 3, state: 96, name: "Đưa xi lanh lực đến vị trí 1 thất bại" },
    Definition { station: 3, state: 100, name: "Cảm biến lực chưa sẵn sàng sau khi đặt về 0" },
    Definition { station: 3, state: 110, name: "Chưa hoàn tất bước đẩy xi lanh đạt lực đo" },
    Definition { station: 3, state: 120, name: "Chưa nhận được kết quả đo khoảng cách" },
    Definition { station: 3, state: 500, name: "Rút xi lanh lực về vị trí 0 thất bại" },
    Definition { station: 3, state: 510, name: "Đẩy cụm kẹp vào thất bại" },
    Definition { station: 3, state: 520, name: "Hạ cụm kẹp thất bại" },
    Definition { station: 3, state: 530, name: "Nhả ép về vị trí 0 thất bại" },
    Definition { station: 3, state: 540, name: "Đưa cụm kiểm tra lực về vị trí gốc thất bại" },
    Definition { station: 3, state: 550, name: "Rút bệ đỡ thất bại" },
    Definition { station: 3, state: 570, name: "Nâng cụm kẹp sau khi lấy gậy thất bại" },
    Definition { station: 3, state: 580, name: "Rút cụm kẹp sau khi lấy gậy thất bại" },
    Definition { station: 5, state: 10, name: "Hạ tay gắp xuống vị trí gắp thất bại" },
    Definition { station: 5, state: 20, name: "Kẹp gậy thất bại" },
    Definition { station: 5, state: 30, name: "Nâng tay gắp sau khi kẹp thất bại" },
    Definition { station: 5, state: 40, name: "Chuyển tay gắp sang vị trí thả thất bại" },
    Definition { station: 5, state: 60, name: "Hạ tay gắp xuống vị trí thả thất bại" },
    Definition { station: 5, state: 80, name: "Nhả kẹp gậy thất bại" },
    Definition { station: 5, state: 90, name: "Nâng tay gắp sau khi thả thất bại" },
    Definition { station: 5, state: 100, name: "Đưa tay gắp về vị trí gốc thất bại" },
];

pub fn station_name(station: u8) -> &'static str {
    match station { 2 => "Trạm BUTT", 3 => "Trạm TIP", 5 => "Trạm tay gắp", _ => unreachable!() }
}
