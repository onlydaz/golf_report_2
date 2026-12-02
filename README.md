# Golf Report V2 — New Ocean Group

Phần mềm desktop thu thập dữ liệu độ cong gậy golf từ PLC Delta AS200 qua Modbus TCP, lưu PostgreSQL và hỗ trợ tra cứu, báo cáo sản xuất.

## 1. Công nghệ chính

React, TypeScript, Vite, Ant Design, Recharts; Tauri 2, Rust, Tokio, SQLx và PostgreSQL. Xuất Excel bằng ExcelJS.

## 2. Chức năng chính

- **Giám sát:** SKU sản xuất, kết quả BUTT/TIP, thống kê OK/NG và biểu đồ các gậy gần nhất.
- **Lịch sử:** lọc và xem chi tiết phép đo đã lưu.
- **Báo cáo:** thống kê chất lượng và xuất Excel.
- **Kết nối PLC:** trạng thái, bộ đếm và nhật ký truyền thông.
- **Công thức đo:** Admin thiết lập/lưu; Operator xem, chọn khách hàng/SKU và nạp bản đã lưu khi đủ điều kiện an toàn.
- **Tài khoản:** đăng nhập, đổi mật khẩu; Admin tạo, sửa tên, khóa/mở khóa và đặt lại mật khẩu Operator.

Kết quả đo luôn có **BUTT P1–P4 + TIP P1**, không phụ thuộc trường Số điểm đo của Recipe. Khi BUTT P1 NG, P2–P4 hiển thị **SKIPPED**, các giá trị là `—`; không lưu lượt đo giả và không tính SKIPPED thành NG. Nếu P1 OK, giữ kết quả thực tế của P2–P4. Mapping thanh ghi, các index cấu hình Recipe và cấu trúc database giữ nguyên.

## 3. Yêu cầu môi trường

Máy phát triển cần Git, Node.js 22 từ 22.12 hoặc Node.js 24, npm và Rust stable qua rustup. Cần PostgreSQL cục bộ hoặc trên máy khác.

**Windows:** cài Visual Studio Build Tools 2022 với workload **Desktop development with C++**, Windows SDK và Microsoft Edge WebView2 Runtime.

**Ubuntu:** cài thư viện build Tauri:

```bash
sudo apt update
sudo apt install git build-essential pkg-config curl wget file \
  libwebkit2gtk-4.1-dev libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev
```

Máy chỉ cài bộ cài không cần Node.js hoặc Rust. Build trên hệ điều hành và kiến trúc tương ứng với máy sử dụng.

## 4. Tải source và chuẩn bị

```bash
git clone https://github.com/onlydaz/golf_report_2.git
cd golf_report_2
npm ci
```

Tạo cấu hình nếu chưa có bằng lệnh phù hợp:

```powershell
# Windows PowerShell
if (!(Test-Path src-tauri/config.toml)) { Copy-Item src-tauri/config.example.toml src-tauri/config.toml }
```

```bash
# Ubuntu
cp -n src-tauri/config.example.toml src-tauri/config.toml
```

## 5. Cấu hình PostgreSQL và PLC

**Windows:** cài PostgreSQL bằng bộ cài dành cho Windows. **Ubuntu:** nếu chưa có dịch vụ cục bộ:

```bash
sudo apt install postgresql postgresql-client
sudo systemctl enable --now postgresql
sudo -u postgres createuser --login --createdb --pwprompt golf_report_app
```

Không tạo lại tài khoản đã tồn tại. Sửa `[database]` trong `src-tauri/config.toml`: `host`, `port`, `user`, `password`, `dbname`. Tài khoản phải truy cập được database `postgres`, có quyền tạo database đích nếu thiếu và đọc/ghi dữ liệu ứng dụng. Không commit mật khẩu.

`[measurement.butt]` và `[measurement.tip]` chỉ chứa `bend_min_mm`, `bend_max_mm` làm giới hạn tham chiếu. Kết quả đo và OK/NG lấy từ PLC.

PLC mặc định trong source: **127.0.0.1:502**, Unit ID **1**. Thông số nằm trong `src-tauri/src/plc/config.rs`; thay đổi cần build lại. Máy chạy phải truy cập được PLC và PostgreSQL.

Alarm dùng catalog cố định theo `X212PI_State_Matrix_Process.xlsx`: 62 cảnh báo BUTT/TIP/tay gắp; các dòng chưa rõ được ghi chú trong `src-tauri/src/alarm/catalog.rs` và chưa kích hoạt. AS200 vùng M chuẩn dùng PDU bằng số M. Bảy vùng FC01: 400–401, 5010–5120, 5200–5400, 5500–5580, 6010–6120, 6500–6580, 7000–7100. Mỗi vòng Poller chỉ thêm tối đa một FC01, cập nhật đủ khoảng 3,5 giây khi không bị Collection/ACK/Recipe hoãn; dữ liệu quá 8 giây được báo cũ.

Alarm tự giám sát khi PLC kết nối, không đọc/ghi cấu hình bật/tắt cũ. Phần mềm không reset lỗi PLC. Bộ lọc Tất cả phân biệt đang cảnh báo, bình thường và chưa có dữ liệu; dữ liệu cũ luôn có nhãn chưa cập nhật. Mọi role được xem và lọc nhật ký; Trưởng nhóm/Admin được xem chi tiết và xuất nhật ký. Chỉ Admin được xóa toàn bộ nhật ký hiện có, không có xóa riêng lịch sử Alarm. Lịch sử tiếp tục dùng nhật ký cục bộ và giữ nguyên nhãn D/Coil của bản ghi cũ.

Thử thủ công với Simulator V2 qua localhost: bật/tắt Coil PDU 5020, 6050, 7020; kiểm tra nhiều lỗi, lịch sử không lặp, bốn tổ hợp 400/401 và giữ trạng thái khi dừng server. Quan sát bảy vùng FC01 trên tab Truyền thông và việc hoãn FC01 trong Collection/ACK/Recipe. Không cần sửa Simulator.

Xác nhận/chuyển SKU và nạp Recipe đều đọc trực tiếp M401 bằng FC01 (AS200 PDU 401) qua Actor hiện có. M401=1 chặn với thông báo “Máy đang chạy. Vui lòng dừng máy trước khi thực hiện.”; đọc lỗi cũng chặn. Collection được chờ hoàn tất đọc/lưu/ACK rồi tạm dừng; DataReady, PC_ReadDone và VALID của hai buffer phải bằng 0, các bộ đếm phải ổn định nhưng không cần bằng nhau. Không reset hoặc đồng bộ bộ đếm PLC.

Xác nhận SKU đã có Recipe sẽ ghi đủ 272 WORD vào D20020–D20291 bằng FC16; SKU chưa thiết lập Recipe sử dụng thông số PLC hiện có. Giữ `max_write_words` hợp lệ 1–123 trong `[recipe_transfer]`; cấu hình 100 chia thành 100 + 100 + 72 WORD. Hai khóa cũ `commissioned`/`confirmation_reference` không còn được sử dụng và được bỏ qua khi đọc cấu hình cũ. M401 được đọc lại trước mỗi khối và trước khi xác nhận SKU. Chỉ xác nhận khi các phản hồi FC16 thành công, dữ liệu đo đã hoàn tất và kết nối không đổi; không đọc lại toàn bộ Recipe để đối chiếu.

Không còn đọc/ghi handshake Recipe D20000–D20019, PC_Cmd, PLC_Ack, PLC_Idle hoặc đối chiếu ActSKU/ActRev. Lỗi sau khi bắt đầu ghi làm SKU chưa xác nhận; không tự ghi lại, rollback hay phục hồi. Thông tin SKU/phiên bản trên UI là thông tin phiên ứng dụng. Sau khởi động hoặc mất kết nối cần xác nhận SKU thủ công. Dữ liệu cũ giữ SKU/session đã chụp khi nhận; dữ liệu chưa xác nhận tiếp tục là “Chưa gán SKU”. ACK thu thập dữ liệu đo và Alarm giữ nguyên.

## 6. Chạy ứng dụng và đóng gói

Từ thư mục gốc, sau khi hoàn tất cấu hình:

```bash
npm run tauri dev
```

Ứng dụng tự kết nối PLC và PostgreSQL. Chỉ chạy một phiên tới cùng PLC tại một thời điểm. `npm run dev` chỉ chạy giao diện.

**Windows:** tạo bộ cài NSIS và MSI:

```powershell
npm run tauri -- build --config src-tauri/tauri.windows.conf.json
```

Chạy bộ cài trong `src-tauri/target/release/bundle/nsis/` hoặc `msi/`. Với bản đã cài, đặt bản sao file mẫu trong source thành `config.toml` cạnh executable, sửa kết nối rồi mở ứng dụng. Giữ file cấu hình có sẵn khi cập nhật.

**Ubuntu:** tạo và cài bộ cài DEB:

```bash
npm run tauri -- build --bundles deb
sudo apt install ./src-tauri/target/release/bundle/deb/golf-report-v2_*.deb
mkdir -p ~/.config/golf-report-v2
cp -n /usr/share/golf-report-v2/config.example.toml ~/.config/golf-report-v2/config.toml
chmod 600 ~/.config/golf-report-v2/config.toml
nano ~/.config/golf-report-v2/config.toml
```

Mở **Phần mềm thu thập dữ liệu độ cong gậy golf** từ menu hoặc chạy `golf-report-v2`. Nếu dùng `XDG_CONFIG_HOME`, đặt cấu hình trong `$XDG_CONFIG_HOME/golf-report-v2/`.

Tạo AppImage bằng `npm run tauri -- build --bundles appimage`; file nằm trong `src-tauri/target/release/bundle/appimage/`.

Khi cập nhật: đóng ứng dụng, lưu thay đổi riêng, chạy `git pull`, `npm ci`, build và cài lại bộ cài mới. Giữ cấu hình và dữ liệu PostgreSQL hiện có.
