<div align="center">

# PortLab

**Terminal Serial + TCP/UDP mã nguồn mở — cắm thiết bị, bấm Kết nối là chạy; cần sâu hơn thì mọi công cụ đều có sẵn.**

[![CI](https://github.com/trungdoanhong/PortLab/actions/workflows/ci.yml/badge.svg)](https://github.com/trungdoanhong/PortLab/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/trungdoanhong/PortLab)](https://github.com/trungdoanhong/PortLab/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

macOS · Windows · Linux &nbsp;|&nbsp; **Tiếng Việt** · [English](README.md)

![Giao diện PortLab](docs/images/screenshot.vi.png)

</div>

## Vì sao là PortLab?

Phần lớn terminal serial hoặc quá đơn sơ, hoặc bắt bạn đọc hàng chục ô cấu hình
trước khi thấy byte đầu tiên. PortLab mở ra **một màn hình đơn giản**: chọn
thiết bị → **Kết nối**. Tốc độ baud được tự dò, thiết bị có tên dễ hiểu
("ESP32 (CP2102)" thay vì `/dev/cu.usbserial-0001`), lỗi được giải thích bằng
lời thường ("Cổng đang được ứng dụng khác sử dụng…"). Khi bạn cần nhiều hơn,
mọi công cụ nâng cao chỉ cách một phím **Ctrl/Cmd+K**.

## Tính năng

**Dùng ngay**
- Danh sách thiết bị với tên thân thiện và chip USB (CH340, CP210x, FTDI, PL2303, CDC-ACM), tự cập nhật khi cắm/rút
- Tự dò tốc độ baud; tự nhớ cấu hình cho từng thiết bị
- Thông báo lỗi dễ hiểu kèm gợi ý cách sửa
- Serial, TCP client (tự kết nối lại), TCP server (nhiều client), UDP — mỗi kết nối một tab

**Xem và gửi dữ liệu**
- Hiển thị ASCII, HEX hoặc cả hai; dấu thời gian tuyệt đối / chênh lệch; màu ANSI
- Tìm kiếm và tô màu theo văn bản, regex hoặc chuỗi hex (hỗ trợ `??`)
- Gửi ASCII / HEX / chuỗi escape (`\r \n \xNN`), tự thêm checksum (CRC-16 Modbus, CRC-16 CCITT, CRC-32, XOR, SUM, LRC) và ký tự xuống dòng
- Gửi lặp theo chu kỳ, gửi cả file
- Ghi log ra `.txt`, `.csv` hoặc `.bin`

**Bảng công cụ (thêm khi cần, kéo thả tự do)**
- Macro trên phím F1–F12
- Thống kê và biểu đồ trực tiếp
- Giải mã giao thức: Modbus RTU, Modbus TCP, NMEA 0183, và bộ giải mã tự định nghĩa
- Tự động phản hồi theo mẫu (ví dụ nhận `PING` → trả `PONG`)
- Script kiểm thử JavaScript
- Cầu nối Serial ↔ TCP/UDP
- Giám sát đường truyền nối tiếp: đứng giữa chương trình và thiết bị (cổng ảo; com0com trên Windows) hoặc nghe hai đường bằng hai bộ chuyển đổi — biết bên nào gửi gì ([docs/monitor.md](docs/monitor.md#giám-sát-một-đường-truyền-nối-tiếp))
- Chia sẻ cổng qua mạng: đưa cổng COM lên mạng (máy chủ/khách TCP, tùy chọn RFC 2217) hoặc tạo cổng COM ảo nối tới bộ chuyển serial–mạng; phiên bất kỳ có thể tự chạy khi mở PortLab ([docs/sharing.md](docs/sharing.md#chia-sẻ-cổng-nối-tiếp-qua-mạng))
- Tín hiệu modem DTR/RTS/CTS/DSR/CD/RI

**Tùy biến**
- Bảng lệnh **Ctrl/Cmd+K** cho mọi thao tác
- Workspace (`.portlab.json`) lưu kết nối, macro, quy tắc và bố cục; template có sẵn cho Modem AT, Modbus RTU, GPS NMEA, TCP server IoT, UDP broadcast
- Plugin bổ sung bộ giải mã, template và script
- Giao diện sáng/tối, tiếng Việt và tiếng Anh
- Tự cập nhật phiên bản mới

## Tải về và cài đặt

Tải bản mới nhất ở trang **[Releases](https://github.com/trungdoanhong/PortLab/releases/latest)**.

| Hệ điều hành | File | Ghi chú |
|---|---|---|
| macOS 10.15+ (Apple Silicon & Intel) | `PortLab_<phiên bản>_universal.dmg` | Mở file, kéo PortLab vào Applications |
| Windows 10/11 (x64) | `PortLab_<phiên bản>_x64-setup.exe` (khuyên dùng) hoặc `.msi` | Không cần quyền quản trị với bản `-setup.exe` |
| Linux x64 | `.AppImage`, `.deb` (Ubuntu/Debian), `.rpm` (Fedora/openSUSE) | Xem lưu ý quyền truy cập cổng bên dưới |

### macOS: "không thể mở vì không xác minh được nhà phát triển"

Nếu bản phát hành chưa được ký và công chứng (notarize) bởi Apple, Gatekeeper sẽ chặn lần mở đầu tiên:

1. Mở PortLab một lần (sẽ bị chặn), rồi vào **System Settings → Privacy & Security**.
2. Kéo xuống, bấm **Open Anyway** cạnh dòng nhắc PortLab, xác nhận bằng mật khẩu.

Nếu macOS báo *"PortLab is damaged"*, chạy lệnh sau rồi mở lại:

```bash
xattr -dr com.apple.quarantine /Applications/PortLab.app
```

### Windows: driver USB-Serial và SmartScreen

- **CH340 / CH341 / CH9102** (nhiều board Arduino Nano, ESP8266, ESP32 giá rẻ): Windows 10/11 thường tự cài qua Windows Update. Nếu thiết bị hiện dấu chấm than vàng trong *Device Manager*, cài driver **CH341SER** từ trang chính thức của WCH.
- **CP210x** (ESP32-DevKitC, NodeMCU…): cài **CP210x USB to UART Bridge VCP Driver** từ Silicon Labs.
- **FTDI**: driver VCP của FTDI (thường có sẵn qua Windows Update).
- Nếu SmartScreen hiện *"Windows protected your PC"* với bản chưa ký: bấm **More info → Run anyway**.

### Linux: quyền truy cập cổng serial

Người dùng thường cần thuộc nhóm `dialout` (Arch Linux: `uucp`) để mở `/dev/ttyUSB*` và `/dev/ttyACM*`:

```bash
sudo usermod -aG dialout $USER
# đăng xuất rồi đăng nhập lại (hoặc khởi động lại) để có hiệu lực
```

Với AppImage: `chmod +x PortLab_*.AppImage` rồi chạy. Trên Ubuntu 22.04+ có thể cần `sudo apt install libfuse2` (24.04: `libfuse2t64`).
Nếu `brltty` chiếm mất cổng CH340 trên Ubuntu, gỡ nó: `sudo apt remove brltty`.

## Bắt đầu trong 3 bước

1. **Cắm thiết bị** (Arduino, ESP32, module GPS, bộ chuyển USB-RS485…) và mở PortLab.
2. **Chọn thiết bị** trong danh sách — PortLab hiện tên dễ hiểu và chip USB.
3. **Bấm Kết nối.** Tốc độ baud được tự dò; dữ liệu hiện ngay trong cửa sổ log. Gõ lệnh ở ô gửi bên dưới và nhấn Enter.

Kết nối mạng? Chọn **TCP client**, **TCP server** hoặc **UDP** trên màn hình bắt đầu, nhập địa chỉ và cổng.
Mọi thao tác khác: nhấn **Ctrl+K** (macOS: **Cmd+K**) và gõ tên lệnh.

**Điều khiển bằng AI (MCP)**
- Cho trợ lý AI (Claude Desktop, Claude Code, Cursor, VS Code) điều khiển PortLab: liệt kê cổng, kết nối, gửi lệnh và đọc phản hồi ngay trong cửa sổ bạn đang xem
- Tắt mặc định; chỉ chạy trên máy này, có mã truy cập; chạy được không cửa sổ cho CI (`portlab mcp --headless`)
- Cài đặt: Cài đặt → Điều khiển bằng AI (MCP) → sao chép đoạn cấu hình. Chi tiết: **[docs/mcp.md](docs/mcp.md#điều-khiển-bằng-ai-mcp)**

Xem hướng dẫn đầy đủ: **[docs/user-guide.md](docs/user-guide.md)**.

## Tài liệu

| Tài liệu | Nội dung |
|---|---|
| [Hướng dẫn sử dụng](docs/user-guide.md) · [English](docs/user-guide.en.md) | Kết nối, gửi nhận, macro, workspace, bảng công cụ, xử lý sự cố |
| [Script kiểm thử](docs/scripting.md) | API JavaScript cho script tự động |
| [Plugin](docs/plugins.md) | Định dạng plugin: bộ giải mã, template, script |
| [Điều khiển bằng AI (MCP)](docs/mcp.md#điều-khiển-bằng-ai-mcp) | Kết nối trợ lý AI, bảo mật, danh sách công cụ |
| [Phát triển](docs/development.md) | Dựng môi trường, chạy thử, test, thiết bị ảo `vdev` |
| [Phát hành](docs/release.md) | Quy trình ra phiên bản, ký số, cập nhật tự động |
| [Kiến trúc](ARCHITECTURE.md) | Tổng quan mã nguồn |
| [Nhật ký thay đổi](CHANGELOG.md) | Các thay đổi theo phiên bản |

## Build từ mã nguồn

Cần **Node.js 22+**, **Rust stable** và các thư viện hệ thống của Tauri (xem [docs/development.md](docs/development.md)).

```bash
git clone https://github.com/trungdoanhong/PortLab.git
cd portlab
npm install
npm run tauri dev      # chạy bản phát triển
npm run tauri build    # tạo bộ cài trong target/release/bundle/
```

Không có phần cứng? Dùng thiết bị ảo đi kèm:

```bash
cargo run -p portlab-virtual-device -- pty --mode at    # macOS/Linux: in ra đường dẫn cổng ảo
cargo run -p portlab-virtual-device -- tcp-server --port 5020 --mode modbus-tcp
```

## Đóng góp

Mọi đóng góp đều được chào đón — báo lỗi, đề xuất, dịch thuật, template, plugin hay mã nguồn.
Đọc [CONTRIBUTING.md](CONTRIBUTING.md) và [Quy tắc ứng xử](CODE_OF_CONDUCT.md).
Báo lỗ hổng bảo mật theo [SECURITY.md](SECURITY.md).

## Giấy phép

[MIT](LICENSE) © 2026 PortLab contributors
