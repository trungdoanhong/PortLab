# Hướng dẫn sử dụng PortLab

*[English version](user-guide.en.md)*

PortLab được thiết kế theo nguyên tắc **màn hình đầu đơn giản, công cụ nâng cao khi cần**.
Bạn chỉ cần chọn thiết bị và bấm Kết nối. Mọi tính năng khác (macro, giải mã,
script, cầu nối…) nằm trong **bảng lệnh Ctrl+K** (macOS: **Cmd+K**) và nút
**+ Thêm bảng**.

Mục lục

1. [Kết nối thiết bị COM (serial)](#1-kết-nối-thiết-bị-com-serial)
2. [Kết nối mạng: TCP client, TCP server, UDP](#2-kết-nối-mạng-tcp-client-tcp-server-udp)
3. [Đọc log](#3-đọc-log)
4. [Gửi dữ liệu](#4-gửi-dữ-liệu)
5. [Macro](#5-macro)
6. [Workspace và template](#6-workspace-và-template)
7. [Các bảng công cụ](#7-các-bảng-công-cụ)
8. [Tự động phản hồi](#8-tự-động-phản-hồi)
9. [Script kiểm thử](#9-script-kiểm-thử)
10. [Cầu nối (bridge)](#10-cầu-nối-bridge)
11. [Ghi log ra file](#11-ghi-log-ra-file)
12. [Cài đặt](#12-cài-đặt)
13. [Phím tắt](#13-phím-tắt)
14. [Xử lý sự cố theo thông báo lỗi](#14-xử-lý-sự-cố-theo-thông-báo-lỗi)
15. [Thử nghiệm không cần phần cứng](#15-thử-nghiệm-không-cần-phần-cứng)
16. [Giám sát đường truyền nối tiếp](#16-giám-sát-đường-truyền-nối-tiếp)
17. [Chia sẻ cổng qua mạng](#17-chia-sẻ-cổng-qua-mạng)

---

## 1. Kết nối thiết bị COM (serial)

1. Cắm thiết bị vào máy. Danh sách trên màn hình bắt đầu tự cập nhật khi cắm/rút.
2. Mỗi dòng hiển thị **tên dễ hiểu** (ví dụ `ESP32 (CP2102)`, `Arduino Uno`,
   `USB Serial (CH340)`), **chip USB** và tên cổng của hệ điều hành
   (`COM3`, `/dev/cu.usbserial-0001`, `/dev/ttyUSB0`).
3. Chọn thiết bị và bấm **Kết nối**.

**Tốc độ baud tự động.** Lần đầu kết nối, PortLab thử lần lượt các tốc độ phổ biến
(115200, 9600, 57600, 38400, 19200, 230400, 460800, 921600, …) và chọn tốc độ cho ra
văn bản đọc được nhiều nhất. Thiết bị im lặng (chỉ trả lời khi được hỏi) có thể
không dò được — khi đó hãy chọn tốc độ bằng tay.

**Cấu hình chi tiết.** Mở phần cấu hình nâng cao của kết nối để đặt:

| Tùy chọn | Mặc định | Ghi chú |
|---|---|---|
| Baud | tự dò | 300 – 4 000 000 tùy chip |
| Data bits | 8 | 5–8 |
| Parity | None | None / Odd / Even |
| Stop bits | 1 | 1 hoặc 2 |
| Flow control | None | None / Software (XON/XOFF) / Hardware (RTS/CTS) |
| DTR / RTS ban đầu | theo driver | Bật/tắt ngay khi mở cổng |

Ký hiệu quen thuộc `9600 8N1` nghĩa là 9600 baud, 8 data bits, không parity, 1 stop bit.

**PortLab nhớ cấu hình theo thiết bị** (theo VID/PID/số serial), nên lần sau cắm lại —
kể cả khi Windows đổi số COM — bạn chỉ cần bấm Kết nối.

**Tách khung (framing).** Dữ liệu nhận về được gom thành từng "khung" (một dòng trong log):

- *Theo khoảng lặng* (mặc định 20 ms): kết thúc khung khi không có byte mới trong N ms.
- *Theo ký tự phân cách*: ví dụ `\n` cho thiết bị gửi theo dòng.
- *Độ dài cố định*: mỗi khung đúng N byte.
- *Không gom*: mỗi lần đọc là một khung.

> **ESP32/Arduino tự khởi động lại khi kết nối?** Nhiều board dùng DTR/RTS để reset.
> Đó là hành vi bình thường. Muốn tránh, đặt DTR và RTS ở trạng thái tắt trong cấu hình nâng cao.

**Đặt tên cho thiết bị.** Rê chuột lên thẻ thiết bị và bấm ✎ để đặt một cái tên dễ nhận ra
("PLC tầng 2", "GPS trên mái") kèm ghi chú nếu muốn. Tên này thành tiêu đề thẻ và tên tab,
và trợ lý AI cũng thấy được (MCP `list_ports`).
- Adapter có số serial USB (CP2102, FTDI, hầu hết các board) giữ nguyên tên ở mọi cổng,
  kể cả khi Windows đổi số COM.
- Adapter không có số serial (đa số CH340) được nhận theo model **và** cổng: cắm sang
  cổng USB khác thì cần đặt tên lại.
- Xoá trống tên rồi lưu, hoặc bấm *Xoá tên*, để bỏ tên.

## 2. Kết nối mạng: TCP client, TCP server, UDP

Trên màn hình bắt đầu, chọn loại kết nối mạng:

**TCP client** — PortLab kết nối tới thiết bị/máy chủ.
Nhập *host* (IP hoặc tên miền) và *cổng*. Nếu mất kết nối, PortLab tự kết nối lại
(mặc định mỗi 2 giây; có thể tắt). Thời gian chờ kết nối mặc định 5 giây.

**TCP server** — PortLab lắng nghe để thiết bị kết nối tới.
Nhập *địa chỉ bind* và *cổng*:
- `127.0.0.1`: chỉ chương trình trên máy này kết nối được.
- `0.0.0.0`: mọi thiết bị trong mạng LAN kết nối được (hệ điều hành có thể hỏi quyền tường lửa).

Mỗi client kết nối vào được hiển thị với địa chỉ `ip:port` trong log. Khi gửi, bạn
chọn gửi cho **tất cả client** hoặc **một client** cụ thể.

**UDP** — gửi/nhận gói tin.
- *Cổng cục bộ*: cổng PortLab lắng nghe (`0` = để hệ điều hành chọn).
- *Host/cổng đích*: nơi nhận gói khi bạn gửi.
- *Broadcast*: bật để gửi tới `255.255.255.255` hoặc địa chỉ broadcast của mạng LAN.

Mỗi gói nhận được ghi kèm địa chỉ người gửi; bạn có thể trả lời đúng người gửi đó.

## 3. Đọc log

Mỗi kết nối có một tab riêng. Cửa sổ log hiển thị các khung theo thứ tự thời gian:
**TX** (bạn gửi) và **RX** (nhận về) có màu khác nhau.

- **Chế độ hiển thị**: `ASCII`, `HEX` hoặc `Cả hai` (hex bên trái, văn bản bên phải).
  Ký tự không in được hiển thị dạng `\r`, `\n`, `\x00`.
- **Dấu thời gian**: *tuyệt đối* (`10:21:04.561`), *chênh lệch* so với khung trước
  (hữu ích để đo thời gian phản hồi), hoặc *tắt*.
- **Màu ANSI**: thiết bị in màu (ESP-IDF, Zephyr, shell Linux) được hiển thị đúng màu.
- **Tìm kiếm**: tìm theo văn bản, regex hoặc chuỗi hex (`0D 0A`, `01 03 ?? ??` với `??`
  là byte bất kỳ). Có thể lọc chỉ TX hoặc chỉ RX.
- **Tô màu**: tạo quy tắc tô màu (ví dụ `ERROR` màu đỏ, `OK` màu xanh). Quy tắc được lưu trong workspace.
- **Tự cuộn**: log tự cuộn theo dữ liệu mới; cuộn lên để xem lại, cuộn xuống cuối để tiếp tục tự cuộn.
- **Xóa log**: chỉ xóa phần hiển thị, không ảnh hưởng file log đang ghi.

PortLab giữ tối đa 100 000 khung gần nhất cho mỗi kết nối (chỉnh trong Cài đặt).

## 4. Gửi dữ liệu

Ô gửi nằm dưới cửa sổ log. Gõ nội dung và nhấn **Enter**.

| Định dạng | Ví dụ | Kết quả |
|---|---|---|
| ASCII | `AT+GMR` | Gửi đúng văn bản (UTF-8) |
| HEX | `01 03 00 00 00 0A` hoặc `0x01,0x03` | Khoảng trắng, dấu phẩy, `0x` được bỏ qua |
| Escape | `AT\r\n`, `\x1B[0m`, `°` | Hỗ trợ `\r \n \t \\ \0 \xNN \uNNNN` |

**Ký tự cuối dòng**: Không / CR / LF / CR+LF — được thêm sau dữ liệu (và sau checksum).

**Checksum** (tính trên dữ liệu đã mã hóa, thêm vào cuối):

| Loại | Kích thước | Thứ tự byte |
|---|---|---|
| CRC-16/MODBUS | 2 byte | byte thấp trước |
| CRC-16/CCITT-FALSE | 2 byte | byte cao trước |
| CRC-32 | 4 byte | byte thấp trước |
| XOR-8, SUM-8, LRC (Modbus ASCII) | 1 byte | — |

Ví dụ: nhập `01 03 00 00 00 0A` ở chế độ HEX, chọn CRC-16/MODBUS → gửi `01 03 00 00 00 0A C5 CD`.

**Gửi lặp**: đặt chu kỳ (ms) và số lần (để trống = lặp đến khi dừng).

**Gửi file**: chọn file, kích thước gói (mặc định 256 byte) và độ trễ giữa các gói —
hữu ích cho thiết bị có bộ đệm nhỏ.

**Lịch sử**: dùng phím mũi tên lên/xuống trong ô gửi để chọn lại lệnh đã gửi.

## 5. Macro

Macro là lệnh gửi được đặt tên, gán vào phím **F1–F12**.

1. Thêm bảng **Macro** (nút **+ Thêm bảng** hoặc Ctrl/Cmd+K → "Macro").
2. Bấm **Thêm**, đặt tên, nhập nội dung với định dạng/checksum/cuối dòng như ô gửi.
3. Chọn phím tắt F1–F12 (tùy chọn). Đặt *chu kỳ lặp* nếu muốn bấm một lần để gửi liên tục.

Macro được lưu trong workspace, nên mỗi dự án có bộ macro riêng.

## 6. Workspace và template

**Workspace** (file `.portlab.json`) lưu toàn bộ phiên làm việc:
các kết nối (và việc có tự kết nối khi mở hay không), macro, quy tắc tô màu,
tự động phản hồi, bộ giải mã và bố cục các bảng.

- **Lưu**: Ctrl/Cmd+S hoặc Ctrl/Cmd+K → "Lưu workspace".
- **Mở**: Ctrl/Cmd+O, hoặc kéo file `.portlab.json` vào cửa sổ.
- Workspace cuối cùng được tự mở lại khi khởi động PortLab.
- Với thiết bị serial, workspace nhớ *thiết bị* (VID/PID/số serial) chứ không chỉ số
  cổng, nên vẫn mở đúng thiết bị khi số COM thay đổi.
- File là JSON thuần, có thể đưa vào Git và chia sẻ cho đồng nghiệp.

**Template** là workspace mẫu đi kèm, mở từ thư viện template (Ctrl/Cmd+K → "Template"):

| Template | Dùng cho |
|---|---|
| Modem AT | ESP-AT, SIM800, module 4G — macro AT, tô màu OK/ERROR |
| Modbus RTU | RS-485 9600 8N1 — lệnh mẫu FC01–FC06 tự thêm CRC, giải mã khung |
| GPS NMEA | Module GPS 9600 — giải mã và tô màu GGA/RMC |
| Máy chủ TCP cho IoT | Lắng nghe cổng 5000, tách dòng, tự trả lời `PING` → `PONG` |
| UDP Broadcast | Tìm thiết bị trong LAN qua cổng 5005 |

Plugin cũng có thể thêm template mới (xem [plugins.md](plugins.md)).

## 7. Các bảng công cụ

Bảng được thêm khi cần qua **+ Thêm bảng** hoặc bảng lệnh Ctrl/Cmd+K, và có thể kéo thả
để ghép cạnh nhau, xếp chồng thành tab hoặc tách ra. Bố cục được lưu trong workspace.

| Bảng | Công dụng |
|---|---|
| Macro | Nút gửi nhanh, phím F1–F12 |
| Thống kê | Số byte/khung TX/RX, tốc độ (byte/s), số lỗi |
| Biểu đồ | Vẽ trực tiếp các giá trị số trích từ dữ liệu nhận (ví dụ `temp=25.3`) |
| Giải mã | Phân tích khung theo giao thức: Modbus RTU, Modbus TCP, NMEA 0183, hoặc bộ giải mã tùy chỉnh/plugin. Trường sai (ví dụ CRC hỏng) được đánh dấu đỏ |
| Tự động phản hồi | Xem [mục 8](#8-tự-động-phản-hồi) |
| Script | Xem [mục 9](#9-script-kiểm-thử) |
| Cầu nối | Xem [mục 10](#10-cầu-nối-bridge) |
| Tín hiệu | Bật/tắt DTR, RTS; theo dõi CTS, DSR, CD, RI; gửi tín hiệu BREAK |

## 8. Tự động phản hồi

Tự động gửi một phản hồi khi dữ liệu nhận được khớp mẫu — dùng để giả lập thiết bị
hoặc trả lời "keep-alive".

1. Thêm bảng **Tự động phản hồi** → **Thêm quy tắc**.
2. **Mẫu**: văn bản, regex hoặc hex. **Phản hồi**: nội dung + định dạng/checksum/cuối dòng.
3. Tùy chọn: độ trễ trước khi trả lời, áp dụng cho một kết nối hay mọi kết nối.

Ví dụ:

| Mẫu | Loại | Phản hồi |
|---|---|---|
| `PING` | văn bản | `PONG\r\n` |
| `^GET (\w+)` | regex (bật *dùng nhóm bắt*) | `VALUE $1=42\r\n` |
| `01 03 ?? ?? 00 01` | hex | `01 03 02 00 2A` + CRC-16/MODBUS |

Mỗi lần một quy tắc kích hoạt, nó được đánh dấu trong bảng để bạn biết quy tắc nào đã chạy.

## 9. Script kiểm thử

Script JavaScript tự động hóa các kịch bản kiểm thử: gửi lệnh, chờ phản hồi, kiểm tra kết quả.
Script chạy trong sandbox (không truy cập file hay mạng) và có giới hạn thời gian.

```js
// Kiểm tra modem AT
send("AT", { lineEnding: "crlf" });
const reply = waitFor("OK", { timeout: 2000 });
expect(reply.includes("OK"), "Modem trả lời OK");

send("AT+CSQ", { lineEnding: "crlf" });
const csq = waitFor("\\+CSQ: (\\d+)", { kind: "regex" });
log("Tín hiệu:", csq);
```

Kết quả hiển thị số lần đạt/không đạt và thời gian chạy. Tài liệu API đầy đủ:
**[scripting.md](scripting.md)**.

## 10. Cầu nối (bridge)

Cầu nối chuyển dữ liệu qua lại giữa hai kết nối đang mở. Ví dụ đưa một thiết bị
serial lên mạng:

1. Mở kết nối serial tới thiết bị.
2. Mở kết nối **TCP server** cổng `5000` (bind `0.0.0.0` nếu máy khác cần truy cập).
3. Thêm bảng **Cầu nối**, chọn hai kết nối, chọn *hai chiều* hoặc *một chiều*, bấm **Bắt đầu**.

Giờ mọi chương trình kết nối TCP tới cổng 5000 sẽ nói chuyện trực tiếp với thiết bị serial.
Bảng hiển thị số byte đã chuyển mỗi chiều. Cầu nối tự dừng (và báo lý do) khi một
trong hai kết nối đóng.

## 11. Ghi log ra file

- **Ghi liên tục**: Ctrl/Cmd+K → "Bắt đầu ghi log", chọn file và định dạng. Biểu tượng
  ghi hiện trên tab khi đang ghi.
- **Xuất log hiện có**: Ctrl/Cmd+K → "Xuất log".

| Định dạng | Nội dung |
|---|---|
| `.txt` | `2026-12-02 10:21:04.561 RX  AT version:2.4.0` — dễ đọc, ký tự lạ được escape |
| `.csv` | `ts_iso,dir,peer,hex,ascii` — mở bằng Excel/LibreOffice, phân tích bằng Python |
| `.bin` | Chỉ byte RX thô, nối liền — dùng để lưu firmware dump, ảnh, dữ liệu nhị phân |

## 12. Cài đặt

- **Giao diện**: Theo hệ thống / Sáng / Tối; cỡ chữ log.
- **Ngôn ngữ**: English (mặc định) / Tiếng Việt — đổi trong Cài đặt.
- **Số khung giữ trong bộ nhớ** cho mỗi kết nối (mặc định 100 000).
- **Tách khung** và **hiển thị** mặc định cho kết nối mới.
- **Kiểm tra cập nhật**: PortLab kiểm tra phiên bản mới trên GitHub khi khởi động và hỏi
  trước khi cài. Tắt nếu bạn không muốn.
- **Plugin**: mở thư mục plugin, tải lại plugin (xem [plugins.md](plugins.md)).

## 13. Phím tắt

Trên macOS dùng **Cmd** thay cho **Ctrl**. Bảng lệnh hiển thị phím tắt bên cạnh mỗi lệnh.

| Phím | Tác dụng |
|---|---|
| **Ctrl+K** | Mở bảng lệnh — gõ để tìm mọi thao tác |
| **Enter** | Gửi nội dung ô gửi |
| **↑ / ↓** (trong ô gửi) | Lịch sử lệnh đã gửi |
| **F1 – F12** | Chạy macro tương ứng |
| **Ctrl+F** | Tìm trong log |
| **Ctrl+L** | Xóa log của tab hiện tại |
| **Ctrl+T** | Kết nối mới |
| **Ctrl+W** | Đóng tab hiện tại |
| **Ctrl+S** | Lưu workspace |
| **Ctrl+O** | Mở workspace |
| **Esc** | Đóng bảng lệnh / hộp thoại |

## 14. Xử lý sự cố theo thông báo lỗi

PortLab hiển thị lỗi bằng lời dễ hiểu. Dưới đây là nguyên nhân thường gặp và cách xử lý.

### "Cổng đang được ứng dụng khác sử dụng"
Một chương trình khác đang mở cổng: Arduino IDE (Serial Monitor), PlatformIO, Cura,
một cửa sổ PortLab khác, `screen`/`minicom`… Đóng chương trình đó rồi kết nối lại.
Trên Windows, đôi khi cần rút ra cắm lại thiết bị.

### "Không có quyền truy cập cổng"
- **Linux**: thêm user vào nhóm `dialout` (`sudo usermod -aG dialout $USER`, rồi đăng nhập lại).
  Arch dùng nhóm `uucp`. Nếu thiết bị CH340 biến mất ngay sau khi cắm trên Ubuntu, gỡ `brltty`.
- **macOS**: kiểm tra *System Settings → Privacy & Security* nếu hệ thống chặn phụ kiện USB mới.
- **Windows**: cổng có thể bị một dịch vụ giữ; khởi động lại máy nếu vẫn lỗi.

### "Không tìm thấy thiết bị" / thiết bị không có trong danh sách
- Dùng cáp USB **có dây dữ liệu** (nhiều cáp chỉ để sạc).
- Cài driver: CH340/CH341 (WCH), CP210x (Silicon Labs), FTDI — xem [README](../README.vi.md#windows-driver-usb-serial-và-smartscreen).
- macOS: thiết bị dùng tên `/dev/cu.*`; một số chip CH340 cũ cần driver của WCH.
- Linux: kiểm tra `dmesg | tail` sau khi cắm để xem thiết bị có được nhận không.

### "Thiết bị đã bị ngắt kết nối"
Thiết bị bị rút, reset, hoặc mất nguồn. PortLab chuyển sang trạng thái *đang kết nối lại*
và tự mở lại cổng khi thiết bị xuất hiện trở lại. Nếu xảy ra liên tục: thử cáp khác,
cổng USB khác (tránh hub không nguồn), hoặc nguồn mạnh hơn cho board.

### "Kết nối bị từ chối"
(TCP client) Có máy ở địa chỉ đó nhưng không có chương trình nào lắng nghe cổng này.
Kiểm tra số cổng, thiết bị/server đã chạy chưa, tường lửa trên máy đích.

### "Hết thời gian chờ"
Không nhận được phản hồi kịp: sai IP, thiết bị chưa vào mạng, tường lửa chặn,
hoặc (khi dò baud) thiết bị không gửi gì. Với dò baud: hãy để thiết bị gửi dữ liệu
(ví dụ reset board) hoặc chọn baud bằng tay.

### "Địa chỉ/cổng đã được sử dụng"
(TCP server / UDP) Một chương trình khác đã lắng nghe cổng này. Chọn cổng khác hoặc
đóng chương trình kia. Trên macOS/Linux: `lsof -i :5000` để tìm chương trình đang dùng cổng.

### "Không tới được máy đích"
Không có đường mạng tới địa chỉ này: sai dải mạng, Wi-Fi khác mạng, VPN. Kiểm tra bằng `ping`.

### "Cấu hình không hợp lệ"
Một giá trị không được hỗ trợ (baud ngoài khả năng của chip, cổng = 0…). Kiểm tra lại cấu hình kết nối.

### "Dữ liệu nhập không hợp lệ"
Nội dung gửi có lỗi: chuỗi HEX có ký tự không phải hex hoặc số chữ số lẻ, chuỗi escape
sai (`\x` phải có đúng 2 chữ số hex). Thông báo chỉ ra vị trí lỗi.

### "Lỗi script"
Script có lỗi cú pháp, ném exception, hoặc `waitFor` hết thời gian chờ. Xem log trong
bảng Script để biết dòng lỗi.

### Log toàn ký tự lạ (`�`, `ÿ`, ký tự rác)
Sai tốc độ baud — dùng dò baud tự động hoặc thử các tốc độ phổ biến. Cũng có thể sai
parity/data bits (ví dụ thiết bị dùng 7E1).

### Không thấy dữ liệu nào
- Kiểm tra dây TX/RX có bị đấu ngược (TX của bộ chuyển nối RX của thiết bị và ngược lại) và có nối GND chung.
- Thiết bị chỉ trả lời khi được hỏi (Modbus, AT): hãy gửi lệnh trước.
- Thiết bị cần DTR/RTS bật (một số board CDC-ACM chỉ gửi khi DTR bật).
- RS-485: kiểm tra A/B, điện trở đầu cuối, và đúng địa chỉ slave.

### Vẫn chưa giải quyết được?
Mở [issue](https://github.com/trungdoanhong/PortLab/issues/new/choose) kèm phiên bản PortLab,
hệ điều hành, chip USB và file log ứng dụng:

| Hệ điều hành | Thư mục log ứng dụng |
|---|---|
| macOS | `~/Library/Logs/io.github.portlab.app/` |
| Windows | `%LOCALAPPDATA%\io.github.portlab.app\logs\` |
| Linux | `~/.local/share/io.github.portlab.app/logs/` |

## 15. Thử nghiệm không cần phần cứng

Mã nguồn PortLab kèm công cụ `vdev` tạo thiết bị ảo: modem AT, slave Modbus,
GPS NMEA, luồng dữ liệu tốc độ cao… qua cổng serial ảo (macOS/Linux) hoặc TCP/UDP.
Xem [development.md](development.md#virtual-devices-vdev).

## 16. Giám sát đường truyền nối tiếp

**Màn hình đầu → Giám sát** (hoặc Ctrl/Cmd+K → *Giám sát mới…*) đặt PortLab vào giữa một
đường truyền nối tiếp để bạn thấy chương trình và thiết bị nói gì với nhau.

- **Giữa chương trình và thiết bị**: chương trình mở một cổng ảo, PortLab chuyển tiếp mọi
  thứ sang cổng thật. Trên macOS/Linux PortLab tự tạo cổng (`/tmp/portlab-…`, hiện trên thanh
  tiêu đề kèm nút sao chép); trên Windows cài [com0com](https://sourceforge.net/projects/com0com/)
  một lần rồi chọn cổng đối. Bạn có thể chèn dữ liệu vào bên nào cũng được (*Gửi tới Device* /
  *Gửi tới App*).
- **Nghe trên dây (2 bộ chuyển đổi)**: hai bộ USB-UART nghe trên hai đường (chỉ nối RX + GND).
  Chỉ đọc, không ảnh hưởng đường truyền.

Mỗi khung có nhãn hướng (`App → Device`, `Device → App`) với hai màu và dấu thời gian chênh
lệch; Tìm (Ctrl/Cmd+F) lọc được theo bên, bảng giải mã ghi rõ bên gửi của từng khung. Các bước
cài đặt, sơ đồ đấu dây, độ trễ và xử lý sự cố: **[monitor.md](monitor.md#giám-sát-một-đường-truyền-nối-tiếp)**.

## 17. Chia sẻ cổng qua mạng

**Màn hình đầu → Chia sẻ** chuyển một đường truyền nối tiếp qua TCP:

- **Chia sẻ cổng COM lên mạng**: thiết bị trên máy này dùng được từ máy khác — PortLab lắng nghe
  như máy chủ TCP (mặc định cổng 5000, mọi mạng hoặc chỉ máy này) hoặc kết nối ra một máy chủ. Mọi
  máy khách thấy dữ liệu thiết bị gửi và ghi được vào nó.
- **Cổng COM ảo từ mạng**: PortLab tạo một cổng ảo (`/tmp/portlab-net-<host>-<port>` trên
  macOS/Linux, cặp com0com trên Windows) nối tới bộ chuyển serial–mạng (Moxa, USR…) hoặc một
  PortLab khác, để chương trình chỉ biết cổng COM dùng được thiết bị đó.

Tùy chọn **RFC 2217** cho phía mạng đổi tốc độ và DTR/RTS. Mỗi khung ghi rõ ai gửi
(`192.168.1.20:51734 → Device`); thanh gửi chọn thiết bị, một máy khách hay mọi máy khách. Máy chủ
TCP không có mật khẩu và không mã hóa — nên chọn *Chỉ máy này* kèm đường hầm SSH hoặc VPN. Phiên
bất kỳ cũng có thể **tự chạy khi mở PortLab** (menu ⋯, hoặc Cài đặt → Khởi động). Hướng dẫn đầy
đủ: **[sharing.md](sharing.md#chia-sẻ-cổng-nối-tiếp-qua-mạng)**.
