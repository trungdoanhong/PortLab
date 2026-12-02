# Monitoring a serial link

*[Tiếng Việt](#giám-sát-một-đường-truyền-nối-tiếp) below.*

PortLab can sit in the middle of a serial link and show **who sent what, and when**: a
program talking to a device, a PLC polling a meter, a microcontroller talking to a
module. Open **Start → Monitor** (or Ctrl/Cmd+K → *New monitor…*).

- [Which mode?](#which-mode)
- [Between a program and a device (virtual port)](#between-a-program-and-a-device-virtual-port)
  - [macOS and Linux](#macos-and-linux)
  - [Windows with com0com](#windows-with-com0com)
- [Hardware tap (2 adapters)](#hardware-tap-2-adapters)
- [Reading a monitor session](#reading-a-monitor-session)
- [Latency and timing-sensitive protocols](#latency-and-timing-sensitive-protocols)
- [Limitations](#limitations)
- [Decoders, scripts and AI assistants](#decoders-scripts-and-ai-assistants)
- [Troubleshooting](#troubleshooting)

## Which mode?

| | **Between a program and a device** | **Hardware tap** |
|---|---|---|
| You need | the program and the device on this computer | two USB-UART adapters and access to the wires |
| How it works | the program opens a virtual port; PortLab forwards every byte to the real port and back | each adapter's RX listens to one line (A→B and B→A) |
| Can inject bytes | yes, to either side | no — read-only |
| Effect on the link | adds ~1–3 ms per chunk | none |
| Typical use | reverse-engineering a PC tool, debugging your own app, recording a session | two devices talking to each other (MCU ⇄ modem, PLC ⇄ drive), timing-critical links |

Both modes show every frame with the side that sent it — `App → Device`, `Device → App`
(or `A → B`, `B → A`) — in two stable colors, with the time since the previous frame.

## Between a program and a device (virtual port)

```
 your program ⇄ virtual port ⇄ PortLab ⇄ real port ⇄ device
```

### macOS and Linux

PortLab creates the virtual port itself (a pseudo-terminal) and puts a link to it at an
easy path, by default `/tmp/portlab-<port name>`, e.g. `/tmp/portlab-cu.usbserial-0001`
or `/tmp/portlab-ttyUSB0`.

1. Close the program you want to watch (it must not hold the real port).
2. In PortLab: **Start → Monitor → Between a program and a device**.
3. Pick the **real device** and its **baud rate**.
4. Keep the suggested **virtual port** path or type your own (an absolute path without spaces).
5. Leave **Follow the program's baud and signals** on: when the program sets a baud rate or
   data format on the virtual port, PortLab applies it to the real port and tells you
   ("App set 9600 8E1 — applied to …").
6. Click **Start monitoring**. The header shows the path to use, with a copy button.
7. In your program, open that path instead of the real port:
   - pyserial: `serial.Serial("/tmp/portlab-ttyUSB0", 9600)`
   - minicom: `minicom -D /tmp/portlab-ttyUSB0`
   - screen: `screen /tmp/portlab-cu.usbserial-0001 115200`
   - Arduino IDE / most GUI tools: type the path if the port box allows it.

The path exists only while the monitor session is connected.

### Windows with com0com

Windows has no built-in virtual ports, so you install **com0com**, a free driver that
creates pairs of linked COM ports. Whatever one end receives, the other end sends.
The program opens one end; PortLab opens the other end and the real port.

**Install (once)**

1. Download com0com from <https://sourceforge.net/projects/com0com/> → *Files* →
   `com0com` → `2.2.2.0` → **`com0com-2.2.2.0-x64-fre-signed.zip`** (or the i386 one on
   32-bit Windows). Use this **signed 2.2.2.0** build: newer unsigned builds need Windows
   *test-signing mode*.
2. Unzip and run the installer. Keep the default components.

**Create a pair** — open *Start menu → com0com → Setup Command Prompt* as administrator
(or run `setupc.exe` from `C:\Program Files (x86)\com0com`):

```
install - -
```

This creates `CNCA0 ⇄ CNCB0`. `list` shows the pairs you have.

**Let the program keep its port name (optional, recommended)**

If the program is set to use, say, `COM3` (the real device) and you can't or don't want to
change that:

1. Give the real device another number: *Device Manager → Ports (COM & LPT) → the device →
   Properties → Port Settings → Advanced → COM Port Number* → e.g. `COM13`. Replug it.
2. Give the program's end of the pair the old name:

   ```
   change CNCA0 PortName=COM3
   ```

Now the program opens `COM3` as usual — and talks to com0com.

**Monitor**

1. PortLab: **Start → Monitor → Between a program and a device**.
2. Real device: `COM13`. Virtual port: `CNCB0` (PortLab lists com0com ports for you).
3. **Start monitoring**, then start the program.

With *Follow the program's baud and signals* on, PortLab passes the program's DTR/RTS to
the device (useful for boards that reset on DTR). com0com does not tell PortLab which baud
rate the program chose: set the device's baud rate in PortLab.

**Revert**

```
change CNCA0 PortName=CNCA0
```

then give the real device its old number back in Device Manager. To delete the pair
completely: `remove 0`. You can also uninstall com0com from *Apps & features*.

## Hardware tap (2 adapters)

Two USB-UART adapters, each connected with **RX and GND only**. Adapter A hears what side
A transmits, adapter B hears what side B transmits. Nothing changes on the link, and
PortLab cannot send.

**TTL UART (3.3 V / 5 V)**

```
   Side A (e.g. MCU)                       Side B (e.g. modem)
   TX  ───────────●──────────────────────────▶ RX
   RX  ◀──────────┼──────────●──────────────── TX
   GND ───────────┼──────────┼──────●───────── GND
                  │          │      │
                  ▼          ▼      │
        Adapter A RX   Adapter B RX │
        Adapter A GND ──────────────┤
        Adapter B GND ──────────────┘

   Adapter TX pins: NOT connected.
```

- Match the voltage: a 3.3 V adapter on a 5 V line needs a 5 V-tolerant RX or a resistor
  divider; a 5 V adapter usually reads a 3.3 V line fine.
- Both adapters must share GND with the link.

**RS-232 (±12 V, DB9)**

Never connect RS-232 to a TTL adapter. Use two **USB-RS232** adapters (they have a level
shifter such as a MAX232 inside). On a DB9 (DTE) pin 2 = RXD, 3 = TXD, 5 = GND:

```
   Side A DB9 pin 3 (TXD) ──▶ Adapter A DB9 pin 2 (RXD)
   Side B DB9 pin 3 (TXD) ──▶ Adapter B DB9 pin 2 (RXD)
   pin 5 (GND) of A, B and both adapters ── common
```

A "Y" cable or a breakout box with screw terminals makes this easy. Each adapter adds one
receiver load (~5 kΩ), which RS-232 drivers handle without trouble.

**RS-485 / half-duplex**

Both sides talk on the same pair, so **one** USB-RS485 adapter connected to A/B (and GND)
hears the whole conversation. Use a normal **Serial port** connection with the
*Line split → On silence* framing; the tap mode (two lines) is not needed. Tell sides apart
by address or function code (the Modbus RTU decoder helps).

Set the **baud rate and format** in the Monitor tab (shared by both adapters), name the
sides in *Advanced options* (e.g. `PLC` / `Drive`), and click **Start monitoring**.

## Reading a monitor session

- The log opens in the per-frame view with **delta timestamps** (time since the previous
  frame). Switch to HEX for binary protocols.
- Each frame has a route tag: `App → Device` (side 1 color) or `Device → App` (side 2 color).
  Bytes you inject are shown as `You → Device`.
- Frames are split **on silence** (20 ms by default): one frame per message on each side.
  Change it under *Advanced options* before starting, or in the session settings (gear).
- **Find (Ctrl/Cmd+F)** has a side filter: *All sides*, *From App*, *From Device*,
  *Injected*. Closing the find bar shows everything again.
- The header chip `App ⇄ Device` opens the details: which port each side uses, the virtual
  port path, and the **line changes** the program made (also shown as short notices).
- **Send bar (proxy only)**: choose *Send to Device* (default) or *Send to App*. Everything
  else works as usual: HEX, checksums, repeat, macros, file send.
- **Tap sessions** have no send bar: they are read-only.

## Latency and timing-sensitive protocols

The proxy forwards bytes as soon as they arrive; it does not wait for whole frames. The
added delay is typically **1–3 ms per chunk** (USB polling plus one hop through the virtual
port). Most protocols do not notice. Be careful with:

- protocols that rely on **inter-character gaps** (Modbus RTU's 3.5-character rule at high
  baud rates): a gap can stretch or a frame can be split into two chunks;
- bootloaders and handshakes with **very short timeouts** (some ROM bootloaders, auto-baud
  sync sequences);
- programs that toggle **DTR/RTS** at precise moments (see limitations).

If the link misbehaves only while monitored, use the **hardware tap** — it does not touch
the timing at all.

## Limitations

- **macOS/Linux virtual ports have no DTR/RTS/CTS/DSR lines.** A program that resets a
  board through DTR (Arduino IDE upload, esptool) can't do it through the proxy. Reset the
  board by hand, or monitor on Windows with com0com, or use a tap.
- **Baud/format mirroring works on macOS/Linux only.** On Windows, com0com does not expose
  the program's settings: set them in PortLab. DTR/RTS are mirrored on Windows.
- The program must be able to open a **path** (macOS/Linux). If it only offers a fixed list
  of ports, use a tap.
- One real port can be in one session only: disconnect a normal Serial tab on that port
  first.
- A tap sees only what is on the two lines; it cannot inject, and adapters must run at the
  link's baud rate.

## Decoders, scripts and AI assistants

Monitor frames are ordinary frames whose `peer` is the side name, so the rest of PortLab
works with them:

- **Protocol decoder panel**: decodes frames from either side; each frame is labelled
  (`App`, `Device`) and you can decode one side only.
- **Statistics / chart**: count both sides (they are received frames).
- **Export / file log**: the CSV `peer` column holds the side.
- **Scripts**: `send(data, { peer: "App" })` injects into the program side; without `peer`
  bytes go to the device. `waitFor()` matches frames from either side.
- **Auto-responses** fire on frames from both sides and reply to the side that sent the
  matching frame (proxy only — a tap cannot send).
- **AI assistants (MCP)** can open monitors themselves (`open_serial_proxy`,
  `open_serial_tap`), read the log with the side of every frame and inject with
  `send … peer: "App"`. See [mcp.md](mcp.md).

## Troubleshooting

| Problem | Fix |
|---|---|
| The program says the port does not exist (macOS/Linux) | Start the monitor first; open exactly the path shown in the header (copy button). |
| "Port busy" when starting | Close the program (or another PortLab tab) that holds the **real** port. |
| Garbage on one side | Baud rate or format mismatch. With mirroring on, check the line-change notices; otherwise set the right baud rate. |
| Program connects but the device never answers | Wrong real port or baud rate; check the device's own settings. |
| Windows: no com0com port in the list | Install com0com 2.2.2.0 signed, run `install - -`, click refresh. |
| Windows: the program can't open COM3 any more | COM3 is still the real device: renumber it in Device Manager, then `change CNCA0 PortName=COM3`. |
| Windows: PortLab picked the wrong end | PortLab opens the end the program does **not** use (`CNCB0`). |
| Board doesn't reset on upload through the proxy | DTR does not cross a macOS/Linux virtual port: reset manually or use a tap. |
| Tap shows only one side | Check that adapter's RX wire and the common GND; swap adapters to rule out a bad one. |
| Tap shows garbage | Wrong baud rate, RS-232 levels on a TTL adapter, or a 5 V line on a 3.3 V-only adapter. |

---

# Giám sát một đường truyền nối tiếp

PortLab có thể đứng giữa một đường truyền nối tiếp và cho bạn thấy **bên nào gửi gì, vào
lúc nào**: một chương trình nói chuyện với thiết bị, PLC hỏi đồng hồ đo, vi điều khiển giao
tiếp với module. Mở **Màn hình đầu → Giám sát** (hoặc Ctrl/Cmd+K → *Giám sát mới…*).

## Chọn chế độ nào?

| | **Giữa chương trình và thiết bị** | **Nghe trên dây** |
|---|---|---|
| Cần có | chương trình và thiết bị trên máy này | hai bộ USB-UART và tiếp cận được dây |
| Cách hoạt động | chương trình mở một cổng ảo; PortLab chuyển tiếp từng byte sang cổng thật và ngược lại | RX của mỗi bộ nghe một đường (A→B và B→A) |
| Chèn dữ liệu | được, vào bên nào cũng được | không — chỉ đọc |
| Ảnh hưởng đường truyền | thêm ~1–3 ms mỗi đoạn | không |
| Dùng khi | tìm hiểu phần mềm trên PC, gỡ lỗi ứng dụng của bạn, ghi lại phiên làm việc | hai thiết bị nói chuyện với nhau (MCU ⇄ modem, PLC ⇄ biến tần), đường truyền nhạy thời gian |

Cả hai chế độ đều hiển thị mỗi khung kèm bên đã gửi — `App → Device`, `Device → App`
(hoặc `A → B`, `B → A`) — với hai màu cố định và thời gian kể từ khung trước.

## Giữa chương trình và thiết bị (cổng ảo)

```
 chương trình ⇄ cổng ảo ⇄ PortLab ⇄ cổng thật ⇄ thiết bị
```

### macOS và Linux

PortLab tự tạo cổng ảo (pseudo-terminal) và đặt một liên kết tới nó ở đường dẫn dễ nhớ,
mặc định `/tmp/portlab-<tên cổng>`, ví dụ `/tmp/portlab-cu.usbserial-0001` hoặc
`/tmp/portlab-ttyUSB0`.

1. Đóng chương trình cần theo dõi (nó không được giữ cổng thật).
2. Trong PortLab: **Giám sát → Giữa chương trình và thiết bị**.
3. Chọn **thiết bị thật** và **tốc độ baud**.
4. Giữ đường dẫn **cổng ảo** gợi ý hoặc tự nhập (đường dẫn tuyệt đối, không dấu cách).
5. Để bật **Theo tốc độ và tín hiệu của chương trình**: khi chương trình đặt tốc độ hay
   khuôn dạng trên cổng ảo, PortLab áp dụng cho cổng thật và báo cho bạn
   ("App set 9600 8E1 — applied to …").
6. Bấm **Bắt đầu giám sát**. Thanh tiêu đề hiện đường dẫn cần dùng, kèm nút sao chép.
7. Trong chương trình, mở đường dẫn đó thay cho cổng thật:
   - pyserial: `serial.Serial("/tmp/portlab-ttyUSB0", 9600)`
   - minicom: `minicom -D /tmp/portlab-ttyUSB0`
   - screen: `screen /tmp/portlab-cu.usbserial-0001 115200`
   - Arduino IDE / đa số công cụ có giao diện: gõ đường dẫn nếu ô chọn cổng cho phép.

Đường dẫn chỉ tồn tại khi phiên giám sát đang kết nối.

### Windows với com0com

Windows không có sẵn cổng ảo, nên bạn cài **com0com** — driver miễn phí tạo ra các cặp cổng
COM nối với nhau: đầu này nhận gì thì đầu kia phát ra đó. Chương trình mở một đầu; PortLab
mở đầu còn lại và cổng thật.

**Cài đặt (một lần)**

1. Tải com0com tại <https://sourceforge.net/projects/com0com/> → *Files* → `com0com` →
   `2.2.2.0` → **`com0com-2.2.2.0-x64-fre-signed.zip`** (hoặc bản i386 cho Windows 32-bit).
   Dùng bản **2.2.2.0 đã ký số** này: các bản mới hơn chưa ký cần bật *test-signing mode*.
2. Giải nén và chạy trình cài đặt, giữ các thành phần mặc định.

**Tạo một cặp cổng** — mở *Start → com0com → Setup Command Prompt* với quyền quản trị
(hoặc chạy `setupc.exe` trong `C:\Program Files (x86)\com0com`):

```
install - -
```

Lệnh này tạo `CNCA0 ⇄ CNCB0`. Lệnh `list` liệt kê các cặp hiện có.

**Để chương trình giữ nguyên tên cổng (không bắt buộc, nên làm)**

Nếu chương trình đang dùng, ví dụ, `COM3` (thiết bị thật) và bạn không thể hoặc không muốn
sửa:

1. Đổi số cho thiết bị thật: *Device Manager → Ports (COM & LPT) → thiết bị → Properties →
   Port Settings → Advanced → COM Port Number* → ví dụ `COM13`. Rút ra cắm lại.
2. Đặt tên cũ cho đầu cổng của chương trình:

   ```
   change CNCA0 PortName=COM3
   ```

Giờ chương trình vẫn mở `COM3` như mọi khi — nhưng là nói chuyện với com0com.

**Giám sát**

1. PortLab: **Giám sát → Giữa chương trình và thiết bị**.
2. Thiết bị thật: `COM13`. Cổng ảo: `CNCB0` (PortLab tự liệt kê các cổng com0com).
3. **Bắt đầu giám sát**, rồi mở chương trình.

Khi bật *Theo tốc độ và tín hiệu của chương trình*, PortLab chuyển DTR/RTS của chương trình
sang thiết bị (hữu ích cho các bo mạch reset bằng DTR). com0com không cho PortLab biết
chương trình chọn tốc độ nào: hãy đặt tốc độ của thiết bị trong PortLab.

**Hoàn tác**

```
change CNCA0 PortName=CNCA0
```

rồi trả lại số cũ cho thiết bị thật trong Device Manager. Xoá hẳn cặp cổng: `remove 0`.
Bạn cũng có thể gỡ com0com trong *Apps & features*.

## Nghe trên dây (2 bộ chuyển đổi)

Hai bộ USB-UART, mỗi bộ **chỉ nối RX và GND**. Bộ A nghe những gì bên A phát, bộ B nghe
những gì bên B phát. Đường truyền không bị thay đổi gì, và PortLab không thể gửi.

**UART mức TTL (3,3 V / 5 V)**

```
   Bên A (ví dụ MCU)                       Bên B (ví dụ modem)
   TX  ───────────●──────────────────────────▶ RX
   RX  ◀──────────┼──────────●──────────────── TX
   GND ───────────┼──────────┼──────●───────── GND
                  │          │      │
                  ▼          ▼      │
            Bộ A RX     Bộ B RX     │
            Bộ A GND ───────────────┤
            Bộ B GND ───────────────┘

   Chân TX của hai bộ: KHÔNG nối.
```

- Khớp mức điện áp: bộ 3,3 V trên đường 5 V cần RX chịu được 5 V hoặc cầu phân áp bằng điện
  trở; bộ 5 V thường đọc được đường 3,3 V.
- Hai bộ phải chung GND với đường truyền.

**RS-232 (±12 V, DB9)**

Không bao giờ nối RS-232 vào bộ TTL. Dùng hai bộ **USB-RS232** (bên trong có IC chuyển mức
như MAX232). Trên đầu DB9 (DTE): chân 2 = RXD, 3 = TXD, 5 = GND:

```
   Bên A DB9 chân 3 (TXD) ──▶ Bộ A DB9 chân 2 (RXD)
   Bên B DB9 chân 3 (TXD) ──▶ Bộ B DB9 chân 2 (RXD)
   chân 5 (GND) của A, B và hai bộ ── nối chung
```

Cáp chữ Y hoặc hộp đấu dây có cầu đấu giúp việc này dễ hơn. Mỗi bộ thêm một tải thu
(~5 kΩ), mạch phát RS-232 chịu được dễ dàng.

**RS-485 / bán song công**

Hai bên nói trên cùng một cặp dây, nên **một** bộ USB-RS485 nối vào A/B (và GND) nghe được
toàn bộ cuộc trao đổi. Dùng kết nối **Cổng COM** bình thường với cách tách khung *Theo khoảng
lặng*; không cần chế độ nghe trên dây (hai đường). Phân biệt hai bên theo địa chỉ hoặc mã
hàm (bộ giải mã Modbus RTU sẽ giúp).

Đặt **tốc độ và khuôn dạng** trong tab Giám sát (dùng chung cho hai bộ), đặt tên hai bên
trong *Tuỳ chọn nâng cao* (ví dụ `PLC` / `Bien tan`), rồi bấm **Bắt đầu giám sát**.

## Đọc một phiên giám sát

- Log mở ở dạng từng khung với **dấu thời gian chênh lệch** (thời gian từ khung trước).
  Chuyển sang HEX cho giao thức nhị phân.
- Mỗi khung có nhãn hướng: `App → Device` (màu bên 1) hoặc `Device → App` (màu bên 2).
  Dữ liệu bạn chèn hiện là `Bạn → Device`.
- Khung được tách **theo khoảng lặng** (mặc định 20 ms): mỗi tin nhắn của mỗi bên là một khung.
  Đổi trong *Tuỳ chọn nâng cao* trước khi bắt đầu, hoặc trong cài đặt phiên (bánh răng).
- **Tìm (Ctrl/Cmd+F)** có bộ lọc theo bên: *Cả hai phía*, *Từ App*, *Từ Device*,
  *Bạn chèn*. Đóng thanh tìm kiếm thì mọi khung hiện lại.
- Chip `App ⇄ Device` trên thanh tiêu đề mở phần chi tiết: mỗi bên dùng cổng nào, đường
  dẫn cổng ảo, và các **thay đổi đường truyền** chương trình đã thực hiện (cũng hiện thành
  thông báo ngắn).
- **Thanh gửi (chỉ chế độ cổng ảo)**: chọn *Gửi tới Device* (mặc định) hoặc *Gửi tới App*.
  Mọi thứ khác dùng như thường: HEX, checksum, gửi lặp, macro, gửi file.
- **Phiên nghe trên dây** không có thanh gửi: chỉ đọc.

## Độ trễ và giao thức nhạy thời gian

Cổng ảo chuyển tiếp byte ngay khi tới, không chờ đủ khung. Độ trễ thêm thường là
**1–3 ms mỗi đoạn** (chu kỳ hỏi USB cộng một bước qua cổng ảo). Đa số giao thức không nhận
ra. Cẩn thận với:

- giao thức dựa vào **khoảng nghỉ giữa các ký tự** (quy tắc 3,5 ký tự của Modbus RTU ở tốc
  độ cao): khoảng nghỉ có thể dài ra hoặc một khung bị tách làm hai đoạn;
- bootloader và bắt tay có **thời gian chờ rất ngắn** (một số bootloader ROM, chuỗi đồng bộ
  tự dò baud);
- chương trình bật/tắt **DTR/RTS** đúng thời điểm (xem giới hạn).

Nếu đường truyền chỉ trục trặc khi bị giám sát, hãy dùng **nghe trên dây** — chế độ này
không ảnh hưởng thời gian.

## Giới hạn

- **Cổng ảo trên macOS/Linux không có DTR/RTS/CTS/DSR.** Chương trình reset bo mạch bằng
  DTR (nạp code bằng Arduino IDE, esptool) không làm được qua cổng ảo. Reset bằng tay, giám
  sát trên Windows với com0com, hoặc dùng nghe trên dây.
- **Theo tốc độ/khuôn dạng chỉ có trên macOS/Linux.** Trên Windows, com0com không cho biết
  thông số của chương trình: hãy đặt trong PortLab. DTR/RTS vẫn được chuyển trên Windows.
- Chương trình phải mở được một **đường dẫn** (macOS/Linux). Nếu nó chỉ cho chọn trong danh
  sách cổng cố định, hãy dùng nghe trên dây.
- Một cổng thật chỉ thuộc một phiên: ngắt tab Cổng COM thường đang mở cổng đó trước.
- Nghe trên dây chỉ thấy những gì có trên hai đường; không chèn được, và hai bộ phải chạy
  đúng tốc độ của đường truyền.

## Bộ giải mã, script và trợ lý AI

Khung giám sát là khung bình thường với `peer` là tên bên gửi, nên các tính năng khác của
PortLab dùng được ngay:

- **Bảng giải mã giao thức**: giải mã khung của cả hai bên; mỗi khung có nhãn (`App`,
  `Device`) và có thể chỉ giải mã một bên.
- **Thống kê / biểu đồ**: tính cả hai bên (đều là khung nhận).
- **Xuất log / ghi log ra file**: cột `peer` của CSV chứa tên bên.
- **Script**: `send(data, { peer: "App" })` chèn vào phía chương trình; không có `peer` thì
  gửi tới thiết bị. `waitFor()` khớp khung của cả hai bên.
- **Tự động phản hồi** chạy với khung của cả hai bên và trả lời đúng bên đã gửi khung khớp
  (chỉ chế độ cổng ảo — nghe trên dây không gửi được).
- **Trợ lý AI (MCP)** tự mở được phiên giám sát (`open_serial_proxy`, `open_serial_tap`),
  đọc log kèm bên gửi của từng khung và chèn dữ liệu bằng `send … peer: "App"`.
  Xem [mcp.md](mcp.md).

## Xử lý sự cố

| Vấn đề | Cách xử lý |
|---|---|
| Chương trình báo cổng không tồn tại (macOS/Linux) | Bắt đầu giám sát trước; mở đúng đường dẫn hiện trên thanh tiêu đề (nút sao chép). |
| Báo "cổng đang bận" khi bắt đầu | Đóng chương trình (hoặc tab PortLab khác) đang giữ cổng **thật**. |
| Một bên toàn ký tự rác | Sai tốc độ hoặc khuôn dạng. Nếu bật theo chương trình, xem thông báo thay đổi; nếu không, đặt đúng tốc độ. |
| Chương trình kết nối được nhưng thiết bị không trả lời | Sai cổng thật hoặc tốc độ; kiểm tra cấu hình của thiết bị. |
| Windows: không thấy cổng com0com | Cài com0com 2.2.2.0 bản đã ký, chạy `install - -`, bấm làm mới. |
| Windows: chương trình không mở được COM3 nữa | COM3 vẫn là thiết bị thật: đổi số trong Device Manager, rồi `change CNCA0 PortName=COM3`. |
| Windows: PortLab mở nhầm đầu | PortLab mở đầu mà chương trình **không** dùng (`CNCB0`). |
| Bo mạch không reset khi nạp code qua cổng ảo | DTR không đi qua cổng ảo macOS/Linux: reset bằng tay hoặc dùng nghe trên dây. |
| Nghe trên dây chỉ thấy một bên | Kiểm tra dây RX của bộ đó và GND chung; đổi chỗ hai bộ để loại trừ bộ hỏng. |
| Nghe trên dây toàn ký tự rác | Sai tốc độ, mức RS-232 vào bộ TTL, hoặc đường 5 V vào bộ chỉ chịu 3,3 V. |
