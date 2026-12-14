# Golf Report V2 — New Ocean Group

Ứng dụng desktop thu thập, giám sát và báo cáo dữ liệu đo độ cong gậy golf từ PLC Delta AS200 thông qua Modbus TCP.

## Chức năng

- Giám sát kết quả đo BUTT/TIP và thống kê OK/NG.
- Tra cứu lịch sử, chi tiết kết quả đo.
- Báo cáo sản xuất và xuất Excel/PDF.
- Quản lý khách hàng, SKU và Recipe.
- Giám sát kết nối và cảnh báo PLC.
- Quản lý tài khoản và phân quyền người dùng.

## Công nghệ

| Thành phần | Công nghệ |
|---|---|
| Frontend | React, TypeScript, Vite |
| UI | Ant Design, Recharts |
| Backend | Rust, Tauri 2, Tokio |
| Database | PostgreSQL, SQLx |
| Communication | Modbus TCP |
| Report | ExcelJS, pdfmake |

## Yêu cầu môi trường

- Git
- Node.js 22.12+ hoặc 24
- Rust stable
- PostgreSQL

**Windows:** Visual Studio Build Tools 2022, C++ Desktop Development và WebView2 Runtime.

**Ubuntu:**

```bash
sudo apt update
sudo apt install git build-essential pkg-config curl wget file \
  libwebkit2gtk-4.1-dev libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev
```

## Cài đặt

```bash
git clone https://github.com/onlydaz/golf_report_2.git
cd golf_report_2
npm ci
```

## Cấu hình

Sao chép `src-tauri/config.example.toml` thành `src-tauri/config.toml`.

- `[database]`: thông tin kết nối PostgreSQL.
- `[measurement]`: giới hạn tham chiếu độ cong BUTT/TIP.
- `[recipe_transfer]`: cấu hình truyền Recipe.

Thông tin kết nối PLC được thiết lập tại `src-tauri/src/plc/config.rs`.

| PLC | Mặc định |
|---|---|
| IP trong source hiện tại | 127.0.0.1 |
| Port | 502 |
| Unit ID | 1 |

Thay đổi địa chỉ PLC cần build lại ứng dụng. Không commit mật khẩu database lên Git.

Địa chỉ loopback trong source hiện tại phục vụ kết nối cục bộ. Khi triển khai, đối chiếu địa chỉ máy đã được xác nhận; không coi bảng trên là địa chỉ PLC tại hiện trường.

## Chạy ứng dụng

```bash
npm run tauri dev
```

Ứng dụng tự động kết nối PLC và PostgreSQL theo cấu hình.

PLC Simulator V2 là công cụ bên ngoài, không được cung cấp trong repository này. Test báo cáo tích hợp cần PostgreSQL và file JSON gồm ba payload thanh ghi (OK, NG BUTT, NG TIP), được simulator xuất bằng `simulator.test_scenarios` và chỉ định qua `TEST_SIMULATOR_RECORDS`.

## Đóng gói

### Windows

```powershell
npm run tauri -- build --config src-tauri/tauri.windows.conf.json
```

Bộ cài NSIS/MSI nằm trong `src-tauri/target/release/bundle/`.

Đặt `config.toml` cạnh executable sau khi cài đặt.

### Ubuntu

```bash
npm run tauri -- build --bundles deb
sudo apt install ./src-tauri/target/release/bundle/deb/golf-report-v2_*.deb
```

File cấu hình:

```text
~/.config/golf-report-v2/config.toml
```

## Cập nhật

Đóng ứng dụng, lưu các thay đổi cấu hình riêng, sau đó:

```bash
git pull --ff-only
npm ci
```

Build và cài đặt phiên bản mới tương ứng với hệ điều hành. Giữ nguyên cấu hình và dữ liệu PostgreSQL hiện có.

---

Developed for New Ocean Group.
