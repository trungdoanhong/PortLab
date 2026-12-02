# Sharing a serial port over the network

*[Tiếng Việt](#chia-sẻ-cổng-nối-tiếp-qua-mạng) below.*

PortLab can carry a serial link over TCP in both directions:

- **Share a COM port on the network** — a device plugged into this computer becomes reachable
  from other computers (like `ser2net`).
- **Virtual COM port from the network** — a program that only knows COM ports talks to a device
  that is somewhere on the network (behind a serial device server, another PortLab, …).

Open **Start → Share** (or Ctrl/Cmd+K → *Share a COM port…* / *Virtual COM from network…*).
Every share is a normal PortLab session: you see the traffic in both directions, can inject
bytes, search, decode and record it — and it can start by itself when PortLab opens.

- [When is this useful?](#when-is-this-useful)
- [Share a COM port on the network](#share-a-com-port-on-the-network)
- [Virtual COM port from the network](#virtual-com-port-from-the-network)
  - [macOS and Linux](#macos-and-linux)
  - [Windows with com0com](#windows-with-com0com)
- [RFC 2217: changing the baud rate over the network](#rfc-2217-changing-the-baud-rate-over-the-network)
- [Reading a share session](#reading-a-share-session)
- [Start automatically when PortLab opens](#start-automatically-when-portlab-opens)
- [Security](#security)
- [Troubleshooting](#troubleshooting)

## When is this useful?

| Situation | Use |
|---|---|
| A lab device is plugged into a PC in the lab; you want to work with it from your desk or from home | **Share a COM port**, TCP server on the lab PC; on your PC connect with PortLab (Network → TCP client) or create a **virtual COM port** pointing at it |
| Several tools must read the same port at once (a logger + a dashboard + your terminal) | **Share a COM port**, TCP server: every client receives everything the device sends |
| Old software can only open `COM5`, but the device now sits behind a Moxa NPort / USR-TCP232 / ESP-Link device server | **Virtual COM port from the network**, connect to the device server's IP and port |
| A device in the field connects *out* to a server (NAT, cellular modem) | **Virtual COM port**, *Wait for connections*; or **Share a COM port**, *Connect to a server* on the field PC |
| Testing: give a simulator or CI job access to real hardware on another machine | **Share a COM port** + pyserial `socket://` or `rfc2217://` |

## Share a COM port on the network

```
 device ⇄ real port ⇄ PortLab ⇄ TCP ⇄ clients on the network
```

1. **Start → Share → Share a COM port on the network.**
2. Pick the **device** and its **baud rate** (Advanced options: data bits, parity, stop bits,
   flow control, the name of the device side in the log).
3. Choose how the network side connects:
   - **Let others connect (TCP server)** — PortLab listens on a port (default **5000**).
     *Listen on*: **All networks** (other computers can connect) or **This computer only**
     (`127.0.0.1`, for programs on this PC or an SSH tunnel). *Max clients* limits how many
     can connect at once (default 8). Clients connect to `<this-PC-IP>:5000`; find this
     computer's IP in its network settings (`ipconfig` on Windows, `ifconfig`/`ip addr` on
     macOS/Linux).
   - **Connect to a server (TCP client)** — PortLab connects out to `host:port` (a relay,
     another PortLab, a cloud service) and reconnects by itself when the link drops.
4. Turn on **RFC 2217** only if the clients speak it (see [below](#rfc-2217-changing-the-baud-rate-over-the-network)).
   Off = plain raw TCP: bytes in, bytes out.
5. Optionally name the session and tick **Start automatically when PortLab opens**.
6. Click **Start sharing**.

What happens:

- Everything the device sends goes to **every** connected client.
- Whatever any client sends goes to the device. (If two clients write at the same time their
  bytes are interleaved — just as if both were typing on the same serial line.)
- Bytes are forwarded as they arrive; the framing setting only affects how the log groups them.

Connecting from the other side:

| Client | How |
|---|---|
| PortLab | Network → TCP client → `<ip>:5000`, or a [virtual COM port](#virtual-com-port-from-the-network) for programs that need a COM port |
| pyserial | `serial.serial_for_url("socket://192.168.1.20:5000")`, or `rfc2217://…` with RFC 2217 on |
| netcat / telnet | `nc 192.168.1.20 5000` (raw) |
| Windows programs that need a COM port | com0com + hub4com, or a commercial "virtual serial port over TCP" driver (most support RFC 2217) |

## Virtual COM port from the network

```
 your program ⇄ virtual port ⇄ PortLab ⇄ TCP ⇄ remote device / server
```

1. **Start → Share → Virtual COM port from the network.**
2. Choose the network side:
   - **Connect to a remote device/server** — host and port of the device server (default
     **4001**, the usual raw-TCP port of Moxa NPort; USR devices often use 8234 or 20108 —
     check the device's web page). PortLab reconnects by itself.
   - **Wait for connections** — PortLab listens on a port and the remote side connects to it.
3. The **virtual port** for your program (see below per OS).
4. The **baud rate / format** the program sees at first. Without RFC 2217 these values only
   matter to the program; the remote device server has its own serial settings (set them on
   its web page).
5. Turn on **RFC 2217** if the remote is an RFC 2217 server — then the baud rate, format and
   (where the OS reports them) DTR/RTS the program sets are sent to the remote.
6. **Start sharing**, then open the virtual port in your program.

### macOS and Linux

PortLab creates the virtual port (a pseudo-terminal) and links it at an easy path:
`/tmp/portlab-net-<host>-<port>` when connecting out (e.g. `/tmp/portlab-net-192.168.1.50-4001`),
`/tmp/portlab-net-<port>` when waiting for connections. You can type another absolute path.
The header of the session shows the path with a copy button.

- pyserial: `serial.Serial("/tmp/portlab-net-192.168.1.50-4001", 9600)`
- minicom: `minicom -D /tmp/portlab-net-192.168.1.50-4001`
- `screen /tmp/portlab-net-192.168.1.50-4001 9600`

The path exists only while the session is connected.

### Windows with com0com

Windows needs the free **com0com** driver to get a pair of linked COM ports. Set it up once as
described in [monitor.md → Windows with com0com](monitor.md#windows-with-com0com) (install the
signed 2.2.2.0 build, `install - -` in the Setup Command Prompt). Then:

1. Optionally give the program's end the name it expects:
   `change CNCA0 PortName=COM5` (in the com0com Setup Command Prompt, as administrator).
2. In PortLab pick **CNCB0** (the other end) as the virtual port. The Share tab lists the
   com0com ports it finds and shows the same setup steps.
3. Your program opens **COM5** (or CNCA0) as usual.

## RFC 2217: changing the baud rate over the network

Raw TCP carries only data bytes. A program at the other end cannot change the baud rate or
toggle DTR/RTS (to reset an Arduino or ESP32, for example). **RFC 2217** (Telnet COM-PORT-OPTION)
adds that control channel inside the same TCP connection.

**Share a COM port** with *Let network clients change baud and DTR/RTS (RFC 2217)* on:
clients that speak RFC 2217 can change the real port's baud rate, data format and DTR/RTS,
and receive modem-line changes. Each change is listed in the session header
("192.168.1.20 set 9600 8E1") and shown as a notification.

**Virtual COM port** with *Pass the program's baud and DTR/RTS to the remote (RFC 2217)* on:
the line settings the program sets on the virtual port are sent to the remote server.

Turn it on only when **both ends** speak RFC 2217 — a raw client would see the Telnet control
bytes as garbage, and an RFC 2217 client talking to a raw server sends them into your device.

Compatible software and devices:

- pyserial: `serial.serial_for_url("rfc2217://192.168.1.20:5000", baudrate=115200)` — and
  `esptool.py --port rfc2217://192.168.1.20:5000?ign_set_control` for flashing ESP32 remotely.
- Serial device servers in "RFC 2217" / "Real COM" mode: Moxa NPort, USR-TCP232, Lantronix,
  Digi PortServer and similar.
- `ser2net` (with `telnet(rfc2217)` / `remctl`), another PortLab with RFC 2217 on.
- Windows: com0com + **hub4com** (`--use-driver=tcp --telnet --rfc2217`), and most commercial
  virtual-serial-over-TCP drivers.

## Reading a share session

Share sessions open in the log view with delta timestamps. Each frame shows its route:

- `Device → clients` — the device sent it, it went to every client (`Program → 192.168.1.50:4001`
  for a virtual port).
- `192.168.1.20:51734 → Device` — a network peer sent it. Every peer has its own color; the
  local side is always teal.
- `You → …` — bytes you injected from the send bar.

The header chip shows both ends (`COM3 ⇄ TCP :5000 · 2 clients` or
`/tmp/portlab-net-… ⇄ 192.168.1.50:4001`), with copy buttons for the virtual port path and the
network address (`localhost:5000`, or `rfc2217://…`), and an **RFC 2217** badge. Click it for
the details: how to connect, the connected peers and the line changes.

The **send bar** chooses who receives what you type: the device / program side, one connected
client, or **all clients**. Find (Ctrl/Cmd+F) can filter frames by sender: the local side, the
network, one peer, or what you injected.

## Start automatically when PortLab opens

Any session — a share, a monitor, a plain serial port — can open by itself every time PortLab
starts:

- when starting a share, tick **Start automatically when PortLab opens**;
- for any open session, ⋯ (More) → **Start automatically when PortLab opens** (tick again to stop);
- **Settings → Startup** lists these sessions: switch one off without deleting it, or remove it.

Combine this with your OS's "open at login" setting to keep a port shared on a lab PC.

## Security

- A TCP server **has no password and no encryption**. Anyone who can reach this computer on
  that port can read everything the device sends and write to it — including commands that
  reconfigure, erase or move machinery.
- Prefer **This computer only** (`127.0.0.1`) and reach it through an **SSH tunnel**
  (`ssh -L 5000:localhost:5000 lab-pc`) or a **VPN** (WireGuard, Tailscale, …) when you are
  outside the lab. Use **All networks** only on a network you trust.
- Never forward the port on your router to the internet.
- The same applies to *Wait for connections* on a virtual port: anyone may connect to it.

## Troubleshooting

| Problem | What to do |
|---|---|
| A firewall prompt appears (macOS: "Do you want the application PortLab to accept incoming network connections?", Windows Defender Firewall) | Allow it for **private** networks if other computers should connect. With *This computer only* nothing is exposed and the prompt can be denied. |
| Other computers cannot connect | Check the IP (`ipconfig` / `ip addr`), that *Listen on* is **All networks**, the firewall (macOS: System Settings → Network → Firewall; Windows: allow PortLab on private networks), and that both computers are on the same network (guest Wi-Fi often isolates clients). Test with `nc <ip> 5000`. |
| "Address already in use" | Another program (or another PortLab session) listens on that port. Pick another port, or close the other one (`lsof -i :5000` on macOS/Linux, `netstat -ano \| findstr :5000` on Windows). |
| "The port is being used by another application" | The COM port is open in another program or tab. Close it there first: a port can only be opened once. |
| Connecting to a device server: "Connection refused" / "Timed out" | Wrong IP/port, the server is in another mode (e.g. *Real COM* instead of *TCP Server*), or it only accepts one connection and something else holds it. |
| The program gets garbage | Baud rate mismatch: on a device server without RFC 2217, set the serial parameters on the server's web page; or turn RFC 2217 on at both ends. Also check that RFC 2217 is not on at only one end. |
| An Arduino/ESP32 does not reset through the share | DTR/RTS only travel with RFC 2217 on both ends (and on macOS/Linux a virtual port does not report DTR/RTS changes). |
| Windows: no com0com ports in the list | Install com0com (see [monitor.md](monitor.md#windows-with-com0com)) and restart PortLab, or type the port name. |
| The virtual path disappears | It exists only while the session is connected; reconnect the session. |

---

# Chia sẻ cổng nối tiếp qua mạng

PortLab chuyển một đường truyền nối tiếp qua TCP theo cả hai chiều:

- **Chia sẻ cổng COM lên mạng** — thiết bị cắm vào máy này dùng được từ máy khác (giống `ser2net`).
- **Cổng COM ảo từ mạng** — chương trình chỉ biết cổng COM nói chuyện với thiết bị nằm đâu đó
  trên mạng (sau một bộ chuyển serial–mạng, một PortLab khác, …).

Mở **Màn hình đầu → Chia sẻ** (hoặc Ctrl/Cmd+K → *Chia sẻ cổng COM…* / *Cổng COM ảo từ mạng…*).
Mỗi phiên chia sẻ là một phiên PortLab bình thường: thấy dữ liệu hai chiều, chèn dữ liệu, tìm,
giải mã, ghi log — và có thể tự chạy khi mở PortLab.

## Khi nào cần?

| Tình huống | Dùng |
|---|---|
| Thiết bị cắm ở máy trong phòng thí nghiệm, bạn muốn làm việc từ bàn mình hoặc ở nhà | **Chia sẻ cổng COM**, máy chủ TCP trên máy phòng lab; ở máy bạn kết nối bằng PortLab (Mạng → TCP client) hoặc tạo **cổng COM ảo** trỏ tới đó |
| Nhiều công cụ cần đọc cùng một cổng (logger + dashboard + terminal) | **Chia sẻ cổng COM**, máy chủ TCP: mọi máy khách nhận hết dữ liệu thiết bị gửi |
| Phần mềm cũ chỉ mở được `COM5`, nhưng thiết bị giờ nằm sau Moxa NPort / USR-TCP232 / ESP-Link | **Cổng COM ảo từ mạng**, kết nối tới IP và cổng của bộ chuyển |
| Thiết bị ngoài hiện trường tự kết nối *ra* máy chủ (NAT, modem 4G) | **Cổng COM ảo**, *Chờ kết nối tới*; hoặc **Chia sẻ cổng COM**, *Kết nối tới máy chủ* trên máy hiện trường |
| Kiểm thử: cho trình mô phỏng hay CI dùng phần cứng thật ở máy khác | **Chia sẻ cổng COM** + pyserial `socket://` hoặc `rfc2217://` |

## Chia sẻ cổng COM lên mạng

```
 thiết bị ⇄ cổng thật ⇄ PortLab ⇄ TCP ⇄ các máy khách trên mạng
```

1. **Màn hình đầu → Chia sẻ → Chia sẻ cổng COM lên mạng.**
2. Chọn **thiết bị** và **tốc độ** (Tùy chọn nâng cao: số bit, parity, bit dừng, điều khiển luồng,
   tên phía thiết bị trong log).
3. Chọn cách phía mạng kết nối:
   - **Cho máy khác kết nối (máy chủ TCP)** — PortLab lắng nghe một cổng (mặc định **5000**).
     *Lắng nghe trên*: **Mọi mạng** (máy khác kết nối được) hoặc **Chỉ máy này** (`127.0.0.1`,
     cho chương trình trên máy này hoặc đường hầm SSH). *Số máy khách tối đa* mặc định 8. Máy
     khách kết nối tới `<IP-máy-này>:5000`; xem IP trong cài đặt mạng (`ipconfig` trên Windows,
     `ifconfig`/`ip addr` trên macOS/Linux).
   - **Kết nối tới máy chủ (TCP client)** — PortLab kết nối ra `host:port` (relay, PortLab khác,
     dịch vụ đám mây) và tự kết nối lại khi mất kết nối.
4. Chỉ bật **RFC 2217** khi máy khách hỗ trợ (xem [bên dưới](#rfc-2217-đổi-tốc-độ-qua-mạng)).
   Tắt = TCP thô: byte vào, byte ra.
5. Có thể đặt tên phiên và đánh dấu **Tự chạy khi mở PortLab**.
6. Bấm **Bắt đầu chia sẻ**.

Kết quả:

- Mọi thứ thiết bị gửi tới **tất cả** máy khách đang kết nối.
- Máy khách nào gửi gì cũng tới thiết bị. (Hai máy khách cùng ghi một lúc thì dữ liệu xen kẽ —
  như hai người cùng gõ trên một đường nối tiếp.)
- Dữ liệu được chuyển tiếp ngay khi tới; cách chia khung chỉ ảnh hưởng cách log gom nhóm.

Kết nối từ phía bên kia:

| Máy khách | Cách |
|---|---|
| PortLab | Mạng → TCP client → `<ip>:5000`, hoặc [cổng COM ảo](#cổng-com-ảo-từ-mạng) cho chương trình cần cổng COM |
| pyserial | `serial.serial_for_url("socket://192.168.1.20:5000")`, hoặc `rfc2217://…` khi bật RFC 2217 |
| netcat / telnet | `nc 192.168.1.20 5000` (thô) |
| Chương trình Windows cần cổng COM | com0com + hub4com, hoặc driver thương mại "virtual serial port over TCP" (đa số hỗ trợ RFC 2217) |

## Cổng COM ảo từ mạng

```
 chương trình ⇄ cổng ảo ⇄ PortLab ⇄ TCP ⇄ thiết bị / máy chủ từ xa
```

1. **Màn hình đầu → Chia sẻ → Cổng COM ảo từ mạng.**
2. Chọn phía mạng:
   - **Kết nối tới thiết bị/máy chủ từ xa** — địa chỉ và cổng của bộ chuyển (mặc định **4001**,
     cổng TCP thô thường gặp của Moxa NPort; USR hay dùng 8234 hoặc 20108 — xem trang web của
     thiết bị). PortLab tự kết nối lại.
   - **Chờ kết nối tới** — PortLab lắng nghe một cổng, phía bên kia kết nối vào.
3. **Cổng ảo** cho chương trình (xem theo hệ điều hành bên dưới).
4. **Tốc độ / khuôn dạng** chương trình thấy lúc đầu. Không có RFC 2217 thì các giá trị này chỉ có
   ý nghĩa với chương trình; bộ chuyển từ xa có thông số nối tiếp riêng (đặt trên trang web của nó).
5. Bật **RFC 2217** nếu phía xa là máy chủ RFC 2217 — khi đó tốc độ, khuôn dạng và (nếu hệ điều
   hành cho biết) DTR/RTS mà chương trình đặt sẽ được gửi tới phía xa.
6. **Bắt đầu chia sẻ**, rồi mở cổng ảo trong chương trình.

### macOS và Linux

PortLab tạo cổng ảo (pseudo-terminal) và đặt liên kết ở đường dẫn dễ nhớ:
`/tmp/portlab-net-<host>-<port>` khi kết nối ra (ví dụ `/tmp/portlab-net-192.168.1.50-4001`),
`/tmp/portlab-net-<port>` khi chờ kết nối. Có thể gõ đường dẫn tuyệt đối khác. Thanh tiêu đề của
phiên hiện đường dẫn kèm nút sao chép.

- pyserial: `serial.Serial("/tmp/portlab-net-192.168.1.50-4001", 9600)`
- minicom: `minicom -D /tmp/portlab-net-192.168.1.50-4001`
- `screen /tmp/portlab-net-192.168.1.50-4001 9600`

Đường dẫn chỉ tồn tại khi phiên đang kết nối.

### Windows với com0com

Windows cần driver miễn phí **com0com** để có một cặp cổng COM nối với nhau. Cài một lần theo
[monitor.md → Windows với com0com](monitor.md#windows-với-com0com) (bản 2.2.2.0 đã ký số,
lệnh `install - -` trong Setup Command Prompt). Sau đó:

1. Nếu cần, đặt cho đầu của chương trình đúng tên nó dùng:
   `change CNCA0 PortName=COM5` (trong Setup Command Prompt của com0com, quyền quản trị).
2. Trong PortLab chọn **CNCB0** (đầu còn lại) làm cổng ảo. Tab Chia sẻ liệt kê các cổng com0com
   tìm thấy và có sẵn các bước cài đặt.
3. Chương trình mở **COM5** (hoặc CNCA0) như bình thường.

## RFC 2217: đổi tốc độ qua mạng

TCP thô chỉ mang byte dữ liệu. Chương trình ở đầu kia không đổi được tốc độ hay bật/tắt DTR/RTS
(ví dụ để reset Arduino, ESP32). **RFC 2217** (Telnet COM-PORT-OPTION) thêm kênh điều khiển đó
vào chính kết nối TCP.

**Chia sẻ cổng COM** với *Cho máy khách mạng đổi tốc độ và DTR/RTS (RFC 2217)*: máy khách hỗ trợ
RFC 2217 đổi được tốc độ, khuôn dạng và DTR/RTS của cổng thật, và nhận thay đổi đường tín hiệu.
Mỗi thay đổi được ghi ở thanh tiêu đề ("192.168.1.20 set 9600 8E1") và hiện thông báo.

**Cổng COM ảo** với *Chuyển tốc độ và DTR/RTS của chương trình tới phía xa (RFC 2217)*: thông số
chương trình đặt trên cổng ảo được gửi tới máy chủ phía xa.

Chỉ bật khi **cả hai đầu** hỗ trợ RFC 2217 — máy khách thô sẽ thấy byte điều khiển Telnet như rác,
và máy khách RFC 2217 nói với máy chủ thô sẽ đẩy các byte đó vào thiết bị.

Phần mềm và thiết bị tương thích:

- pyserial: `serial.serial_for_url("rfc2217://192.168.1.20:5000", baudrate=115200)` — và
  `esptool.py --port rfc2217://192.168.1.20:5000?ign_set_control` để nạp ESP32 từ xa.
- Bộ chuyển serial–mạng ở chế độ "RFC 2217" / "Real COM": Moxa NPort, USR-TCP232, Lantronix,
  Digi PortServer…
- `ser2net` (với `telnet(rfc2217)` / `remctl`), một PortLab khác có bật RFC 2217.
- Windows: com0com + **hub4com** (`--use-driver=tcp --telnet --rfc2217`), và đa số driver thương
  mại "virtual serial over TCP".

## Đọc một phiên chia sẻ

Phiên chia sẻ mở ở dạng log, dấu thời gian chênh lệch. Mỗi khung có nhãn hướng:

- `Device → clients` — thiết bị gửi, tới mọi máy khách (`Program → 192.168.1.50:4001` với cổng ảo).
- `192.168.1.20:51734 → Device` — một máy trên mạng gửi. Mỗi máy một màu; phía máy này luôn màu
  xanh ngọc.
- `You → …` — dữ liệu bạn chèn từ thanh gửi.

Chip trên thanh tiêu đề hiện hai đầu (`COM3 ⇄ TCP :5000 · 2 máy khách` hoặc
`/tmp/portlab-net-… ⇄ 192.168.1.50:4001`), có nút sao chép đường dẫn cổng ảo và địa chỉ mạng
(`localhost:5000`, hoặc `rfc2217://…`), và nhãn **RFC 2217**. Bấm vào để xem chi tiết: cách kết nối,
các máy đang kết nối và các thay đổi đường truyền.

**Thanh gửi** chọn ai nhận dữ liệu bạn gõ: phía thiết bị / chương trình, một máy khách, hoặc
**mọi máy khách**. Tìm (Ctrl/Cmd+F) lọc được khung theo bên gửi: phía máy này, phía mạng, một máy,
hoặc dữ liệu bạn chèn.

## Tự chạy khi mở PortLab

Phiên bất kỳ — chia sẻ, giám sát, cổng nối tiếp thường — đều có thể tự mở mỗi khi PortLab khởi động:

- khi bắt đầu chia sẻ, đánh dấu **Tự chạy khi mở PortLab**;
- với phiên đang mở, ⋯ (Thêm) → **Tự chạy khi mở PortLab** (bấm lại để thôi);
- **Cài đặt → Khởi động** liệt kê các phiên này: tắt tạm mà không xóa, hoặc xóa hẳn.

Kết hợp với tùy chọn "mở khi đăng nhập" của hệ điều hành để máy phòng lab luôn chia sẻ cổng.

## Bảo mật

- Máy chủ TCP **không có mật khẩu và không mã hóa**. Ai tới được máy này qua cổng đó đều đọc được
  mọi thứ thiết bị gửi và ghi được vào thiết bị — kể cả lệnh cấu hình lại, xóa dữ liệu hay làm máy
  móc chuyển động.
- Nên chọn **Chỉ máy này** (`127.0.0.1`) và truy cập qua **đường hầm SSH**
  (`ssh -L 5000:localhost:5000 may-lab`) hoặc **VPN** (WireGuard, Tailscale, …) khi ở ngoài.
  Chỉ dùng **Mọi mạng** trong mạng tin cậy.
- Đừng mở cổng (port forwarding) trên router ra Internet.
- Điều tương tự áp dụng cho *Chờ kết nối tới* của cổng ảo: ai cũng kết nối vào được.

## Xử lý sự cố

| Vấn đề | Cách xử lý |
|---|---|
| Hiện hộp thoại tường lửa (macOS: "Do you want the application PortLab to accept incoming network connections?", Windows Defender Firewall) | Cho phép với mạng **riêng (private)** nếu máy khác cần kết nối. Với *Chỉ máy này* thì không có gì mở ra ngoài, có thể từ chối. |
| Máy khác không kết nối được | Kiểm tra IP (`ipconfig` / `ip addr`), *Lắng nghe trên* là **Mọi mạng**, tường lửa (macOS: System Settings → Network → Firewall; Windows: cho phép PortLab trên mạng private), và hai máy cùng mạng (Wi-Fi khách thường cách ly máy). Thử bằng `nc <ip> 5000`. |
| "Địa chỉ/cổng đã được sử dụng" | Chương trình khác (hoặc phiên PortLab khác) đang lắng nghe cổng đó. Chọn cổng khác hoặc đóng chương trình kia (`lsof -i :5000` trên macOS/Linux, `netstat -ano \| findstr :5000` trên Windows). |
| "Cổng đang được ứng dụng khác sử dụng" | Cổng COM đang mở ở chương trình hay tab khác. Đóng ở đó trước: một cổng chỉ mở được một lần. |
| Kết nối bộ chuyển: "Kết nối bị từ chối" / "Hết thời gian chờ" | Sai IP/cổng, bộ chuyển đang ở chế độ khác (ví dụ *Real COM* thay vì *TCP Server*), hoặc nó chỉ nhận một kết nối và đang có kết nối khác. |
| Chương trình nhận toàn rác | Lệch tốc độ: với bộ chuyển không dùng RFC 2217, đặt thông số nối tiếp trên trang web của nó; hoặc bật RFC 2217 ở cả hai đầu. Kiểm tra RFC 2217 không bị bật chỉ ở một đầu. |
| Arduino/ESP32 không reset qua chia sẻ | DTR/RTS chỉ đi qua khi cả hai đầu bật RFC 2217 (và trên macOS/Linux cổng ảo không báo thay đổi DTR/RTS). |
| Windows: không thấy cổng com0com | Cài com0com (xem [monitor.md](monitor.md#windows-với-com0com)) rồi mở lại PortLab, hoặc gõ tên cổng. |
| Đường dẫn cổng ảo biến mất | Nó chỉ tồn tại khi phiên đang kết nối; hãy kết nối lại phiên. |
