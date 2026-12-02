# AI control (MCP)

*[Tiếng Việt bên dưới](#điều-khiển-bằng-ai-mcp)*

PortLab includes a [Model Context Protocol](https://modelcontextprotocol.io) (MCP)
server. MCP is the standard way AI assistants such as **Claude Desktop, Claude Code,
Cursor and VS Code (Copilot)** use tools. With it, an assistant can list your serial
ports, open a connection, send commands, read the replies and close the port again,
all inside the PortLab window you are looking at.

Example prompts:

- "Connect to my ESP32 and read the firmware version."
- "Open COM5 at 9600 baud, send `AT+CSQ` and tell me the signal quality."
- "Poll Modbus slave 1, holding registers 0–9 on /dev/ttyUSB0, and decode the reply."
- "Start a TCP server on port 5000 and tell me what the device sends when it connects."
- "Write a test script that sends `PING` ten times and checks every reply is `PONG`."
- "Sit between my configuration tool and /dev/ttyUSB0 (`open_serial_proxy`) and explain the protocol they speak."
- "Share COM3 on the network on port 4001 with RFC 2217, and start it every time PortLab starts."

## Turning it on

AI control is **off by default**.

1. Open **Settings → AI control (MCP)** (or `Ctrl/Cmd+K` → "AI control").
2. Switch it on. PortLab starts a local server on `http://127.0.0.1:47820/mcp` and
   creates a random access token.
3. Copy the setup snippet for your assistant from the same page (the paths and the
   token are filled in for you), then restart or reload the assistant.

While AI control is on, the toolbar shows an AI chip with the number of connected
assistants. Click it to see every tool call as it happens. Sessions an assistant
opens appear as normal tabs, with a small AI badge.

## Connecting an assistant

There are two ways to connect. Both drive the same, visible PortLab app.

**1. stdio (recommended).** The assistant starts `portlab mcp` (the PortLab program
with the argument `mcp`). If PortLab is running with AI control on, `portlab mcp`
forwards everything to it. No token is needed in the config file: it is read from
PortLab's data folder. If the app is not running, `portlab mcp` runs PortLab's
engine on its own, without a window (see *Headless mode*).

**2. HTTP.** Clients that support remote MCP servers can connect straight to
`http://127.0.0.1:47820/mcp` with the header `Authorization: Bearer <token>`.

Replace `<exe>` below with the path shown in Settings → AI control. Typical paths:

| OS | `<exe>` |
|---|---|
| macOS | `/Applications/PortLab.app/Contents/MacOS/portlab` |
| Windows | `C:\Users\<you>\AppData\Local\PortLab\portlab.exe` |
| Linux (.deb/.rpm) | `/usr/bin/portlab` |
| Linux (AppImage) | the path of the `.AppImage` file |

### Claude Desktop

Edit `claude_desktop_config.json` (Claude → Settings → Developer → Edit Config;
macOS: `~/Library/Application Support/Claude/`, Windows: `%APPDATA%\Claude\`):

```json
{
  "mcpServers": {
    "portlab": { "command": "<exe>", "args": ["mcp"] }
  }
}
```

On Windows write backslashes doubled: `"C:\\Users\\me\\AppData\\Local\\PortLab\\portlab.exe"`.
Restart Claude Desktop.

### Claude Code

```sh
claude mcp add portlab -- "<exe>" mcp
# or over HTTP:
claude mcp add --transport http portlab http://127.0.0.1:47820/mcp --header "Authorization: Bearer <token>"
```

### Cursor

`~/.cursor/mcp.json` (all projects) or `.cursor/mcp.json` (one project) uses the same
`mcpServers` block as Claude Desktop. For HTTP:

```json
{
  "mcpServers": {
    "portlab": {
      "url": "http://127.0.0.1:47820/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

### VS Code (GitHub Copilot agent mode)

`.vscode/mcp.json` in your project, or **MCP: Open User Configuration**:

```json
{
  "servers": {
    "portlab": { "type": "stdio", "command": "<exe>", "args": ["mcp"] }
  }
}
```

For HTTP use `{ "type": "http", "url": "http://127.0.0.1:47820/mcp", "headers": { "Authorization": "Bearer <token>" } }`.

### Other clients

Any MCP client works: stdio command `<exe> mcp`, or streamable HTTP at
`http://127.0.0.1:<port>/mcp` with a bearer token.

### Command-line options

```
portlab mcp [--headless | --connect] [--data-dir <path>]
```

| Option | Meaning |
|---|---|
| *(none)* | Drive the running app if AI control is on in it, else run headless |
| `--connect` | Require the running app; exit with an error if it is not available |
| `--headless` | Always run a private engine in this process, even if the app is running |
| `--data-dir <path>` | Use another PortLab data folder (also `PORTLAB_DATA_DIR`) |

`portlab --version` prints the version. Logs go to stderr (`RUST_LOG=debug` for more);
stdout carries only MCP messages.

## Headless mode (CI, servers, hardware-in-the-loop)

`portlab mcp --headless` runs PortLab's engine without any window. It uses the same
data folder as the app (settings, device profiles, plugins), so saved baud rates and
plugins work. This is handy for automated hardware tests driven by an AI agent in CI.

From a source checkout you can build a small stand-alone binary that does the same
without the GUI libraries: `cargo build --release -p portlab-mcp` →
`target/release/portlab-mcp` (same options as `portlab mcp`).

Only one program can open a serial port at a time: if the PortLab app has a port
open, a headless server cannot open it too (error `portBusy`).

## Security

- **Off by default.** Nothing listens until you switch AI control on.
- **This computer only.** The HTTP server binds to `127.0.0.1`; other machines on
  the network cannot reach it.
- **Token.** Every HTTP request must carry `Authorization: Bearer <token>` (compared
  in constant time). The token is a random 256-bit value stored in
  `<data folder>/mcp-token`, readable only by your user. **Regenerate** it in Settings
  if it leaks; connected HTTP clients then need the new one (stdio clients pick it up
  automatically).
- **No web pages.** Requests from browser pages on other sites are rejected (Origin and
  Host checks), which blocks DNS-rebinding attacks.
- **An AI cannot change its own access.** `update_settings` refuses `mcpEnabled` and
  `mcpPort`; only you can change them in the app.
- While the server runs, `<data folder>/mcp.json` holds its URL and token so
  `portlab mcp` can find it. It is deleted when AI control is turned off or PortLab exits.

What an assistant **can** do once connected, so only connect assistants you trust:

- open and close serial ports and network connections, including **listening on
  network ports** (TCP server / UDP);
- **send data to your hardware** (commands, firmware bytes, files), toggle DTR/RTS
  (which can reset boards) and send breaks;
- **run JavaScript test scripts** (sandboxed: they can only use PortLab's script API);
- **write files** via `export_log` / `start_file_log` and read files via `send_file`
  (to send them to a device);
- change app settings (except AI control) and auto-response rules.

Data folder: macOS `~/Library/Application Support/io.github.portlab.desktop`,
Windows `%APPDATA%\io.github.portlab.desktop`, Linux `~/.config/io.github.portlab.desktop`.

## How assistants see the data

Every connection is a **session** with an id. Its log is a list of **frames**:

```json
{"seq": 42, "dir": "rx", "ts": "2026-12-02T10:21:04.561234Z", "len": 14, "text": "AT version:2.4\r\n"}
```

- `dir` is `tx` (sent by PortLab) or `rx` (received). `seq` increases by one per frame
  and is shared by TX and RX, so it is a reliable cursor: `read {after_seq}` returns
  only newer frames and a `nextCursor` for the next call.
- `text` is the data as UTF-8 with non-printable bytes escaped (`\r`, `\n`, `\xNN`);
  ask for `encoding: "hex"` or `"both"` for binary protocols.
- `peer` is the remote `ip:port` on TCP-server and UDP sessions, and the side that
  sent the bytes on monitor sessions (`App` / `Device` for a serial proxy, `A` / `B`
  or your names for a tap).
- Tool results start with a one-line summary followed by JSON. Large results are capped
  at about 64 KB and marked `"truncated": true`; page with `read`.
- Failures are tool errors with a code: `portBusy`, `permissionDenied`, `notFound`,
  `disconnected`, `connectionRefused`, `timeout`, `addressInUse`, `hostUnreachable`,
  `invalidConfig`, `invalidInput`, `io`, `script`, `other`.

## Tool reference

Parameters marked `?` are optional. Data formats: `format` = `ascii` (default) ·
`hex` (`"01 03 0A FF"`) · `escaped` (`"AT\r\n"`); `checksum` = `none` · `crc16_modbus` ·
`crc16_ccitt` · `crc32` · `xor8` · `sum8` · `lrc`; `line_ending` = `none` · `cr` · `lf` ·
`crlf`; pattern `kind` = `text` (case-insensitive substring) · `regex` · `hex` (`??` = any
byte). `framing` = `{mode: "none"}` · `{mode: "timeout", ms}` ·
`{mode: "delimiter", delimiter: "\n", include?, timeout_ms?}` · `{mode: "length", len, timeout_ms?}`.

### Status and devices

| Tool | Parameters | Result |
|---|---|---|
| `get_status` | – | version, mode (`app`/`headless`), open sessions, port count |
| `list_ports` | – | serial ports with friendly names, user `alias`/`aliasNote`, USB VID/PID, chip, `openInSession` |
| `set_port_alias` | `port`, `name?`, `note?` | name the device on a port so it is recognised next time (empty name removes it) |
| `detect_baud` | `port`, `probe?` (escaped text), `candidates?`, `listen_ms?` | best baud, confidence, scores |

### Sessions

| Tool | Parameters | Result |
|---|---|---|
| `open_serial` | `port`, `baud?` (number or `"auto"`; default: saved device profile, else 115200), `data_bits?`, `parity?`, `stop_bits?`, `flow?`, `dtr?`, `rts?`, `framing?`, `name?` | session |
| `open_tcp_client` | `host`, `port`, `auto_reconnect?` (true), `connect_timeout_ms?`, `framing?`, `name?` | session |
| `open_tcp_server` | `port` (0 = any), `bind?` (`0.0.0.0`), `max_clients?`, `framing?`, `name?` | session (with the real port) |
| `open_udp` | `local_port`, `bind?`, `remote_host?`, `remote_port?`, `broadcast?`, `framing?`, `name?` | session |
| `open_serial_proxy` | `device_port`, `baud?` (default: saved profile, else 115200), `data_bits?`, `parity?`, `stop_bits?`, `flow?`, `virtual_port?`, `app_name?` (`App`), `device_name?` (`Device`), `mirror?` (true), `framing?`, `name?` | session + `virtualPort` (the port the program must open) |
| `open_serial_tap` | `a_port`, `b_port`, `baud?` (115200), `data_bits?`, `parity?`, `stop_bits?`, `a_name?` (`A`), `b_name?` (`B`), `framing?`, `name?` | session (read-only) |
| `share_serial_port` | `port`, `baud?` (default: saved profile, else 115200), `data_bits?`, `parity?`, `stop_bits?`, `flow?`, `mode` (`server` \| `client`), `listen_port?` (server; 0/omitted = any free port), `bind?` (`0.0.0.0`), `host?` + `remote_port?` (client), `rfc2217?` (false), `auto_start?` (false), `name?` | session + `listenPort` or `remote`, `startupId` with `auto_start` |
| `create_virtual_port` | `mode` (`client` \| `server`), `host?` + `remote_port?` (client), `listen_port?` (server), `virtual_port?`, `baud?` (115200), `rfc2217?` (false), `auto_start?` (false), `name?` | session + `virtualPort` (the port programs must open), `startupId` with `auto_start` |
| `list_startup_sessions` | – | sessions PortLab opens when it starts: `id`, `name`, `enabled`, `type`, `target`, `session` (the open session belonging to it) |
| `remove_startup_session` | `id` | – (an open session stays open) |
| `list_sessions` | – | sessions incl. ones the user opened |
| `close_session` | `session` | – |
| `rename_session` | `session`, `name` | – |
| `set_framing` | `session`, `framing` | – |

### Monitor (protocol debugging)

`open_serial_proxy` puts PortLab **between a program and a serial device**: PortLab
opens `device_port` and creates a virtual port; the program opens that virtual port
instead of the real one. Bytes are forwarded unchanged and immediately in both
directions and logged as `rx` frames whose `peer` is the sender (`App` = the program,
`Device`). Framing only changes how frames are grouped for display, never the
forwarding.

- **macOS / Linux**: the virtual port is a symlink, `/tmp/portlab-<device>` by default
  (`virtual_port` picks another path; an existing regular file is never overwritten).
  It is removed when the session closes. Its path is in the result (`virtualPort`) and
  in the session config.
- **Windows**: install [com0com](https://com0com.sourceforge.net/) and pass PortLab's
  end of the pair as `virtual_port` (e.g. `"CNCB0"`, required); the program opens the
  other end (e.g. `"CNCA0"`).
- `mirror` (default on): when the program changes baud / data bits / parity / stop bits
  (macOS/Linux) or toggles DTR/RTS (com0com), the device follows and a notice event
  reports it (`App set 9600 8E1 — applied to …`); the session config shows the new
  device settings.
- Inject data with `send` / `send_and_wait` and `peer: "Device"` (to the device, also
  the default) or `peer: "App"` (to the program, as if the device had sent it);
  `send_and_wait` then waits for that side's reply. TX frames carry the target side as
  `peer`. `set_signals` / `send_break` act on the device port.

`open_serial_tap` listens passively with **two receive-only adapters**: adapter `a_port`
on the line side A transmits on, `b_port` on side B's. Frames are `rx` with `peer` = the
side name. Sending is rejected (`invalidConfig`). If one adapter is unplugged the
session goes `reconnecting` (the message names the side) while the other keeps
capturing.

### Port sharing

`share_serial_port` exposes a serial device on the network, like ser2net. In `server`
mode PortLab listens on `listen_port` (up to 8 clients): everything the device sends
goes to every client, and data from any client goes to the device. In `client` mode
PortLab connects to `host:remote_port` and reconnects automatically; while the network
is down the session is `reconnecting` but the serial side keeps capturing. Bytes are
forwarded immediately; a client that stops reading (more than 1 MB behind) is
disconnected with a notice instead of slowing the others down.

`create_virtual_port` does the opposite: it creates a virtual serial port connected
to a remote device server (`client`) or waiting for one to connect (`server`), so a
program that only knows COM ports can reach the remote device. The program opens the
returned `virtualPort` (macOS/Linux: `/tmp/portlab-net-<host>-<port>` by default;
Windows: install com0com and pass PortLab's end of the pair as `virtual_port`).

- Frames are `rx` with `peer` = the sender: `Device` / `Program` (the local side) or
  the network address (`ip:port`). `send` with `peer: "Device"` (or `"Program"`) writes
  to the local side, `peer: "<ip:port>"` to one network peer, no peer to every network
  peer.
- `rfc2217: true` speaks RFC 2217 (Telnet COM-PORT-OPTION). On a shared serial port,
  clients (e.g. pyserial `rfc2217://host:port`, com0com's com2tcp, device-server
  drivers) can change baud, data bits, parity, stop bits, flow control, DTR/RTS and
  break, and get modem-line changes; each change is a notice
  (`192.168.1.20:51734 set 9600 8E1`). On a virtual port, the settings the program
  sets are sent to the remote (`Program set 9600 8N1 — sent to 192.168.1.50:4001`),
  and `set_signals` / `send_break` act on the remote port. Without it the connection
  is plain raw TCP.
- `auto_start: true` saves the session as a startup session: PortLab opens it again
  every time it starts (serial ports that are not plugged in yet are retried for a
  minute). `list_startup_sessions` / `remove_startup_session` manage them. A headless
  `portlab mcp` does not open startup sessions.

### Data

| Tool | Parameters | Result |
|---|---|---|
| `send` | `session`, `data`, `format?`, `checksum?`, `line_ending?`, `peer?` (TCP server/UDP client, or proxy side `App`/`Device`) | bytes, TX seq range, `nextCursor` |
| `send_and_wait` | send parameters + `expect?`, `kind?`, `timeout_ms?` (2000), `idle_ms?` (150), `encoding?` | reply frames, `text`, `matched`, `timedOut`, `nextCursor` |
| `read` | `session`, `after_seq?`, `last?` (50), `dir?`, `filter?`, `kind?`, `encoding?`, `max_frames?` | frames, `nextCursor`, `hasMore` |
| `wait_for` | `session`, `pattern`, `kind?`, `timeout_ms?` (5000), `after_seq?`, `dir?` | `matched`, frames |
| `set_signals` | `session`, `dtr?`, `rts?` | – (serial) |
| `send_break` | `session`, `duration_ms?` (250) | – (serial) |
| `start_repeat` | send parameters + `interval_ms`, `count?` | job id |
| `stop_repeat` | `job` | – (also stops `send_file`) |
| `send_file` | `session`, `path` (absolute), `chunk_size?`, `delay_ms?`, `peer?` | job id |

`send_and_wait` subscribes **before** sending, so a fast reply is never missed. With
`expect` it returns as soon as the received data matches; without it, once the device
has been quiet for `idle_ms` after the first reply.

### Logs

| Tool | Parameters | Result |
|---|---|---|
| `clear_log` | `session` | – |
| `export_log` | `session`, `path` (absolute), `format?` (`txt`/`csv`/`bin`, default from the extension) | frames written |
| `start_file_log` | `session`, `path`, `format?` | – |
| `stop_file_log` | `session` | – |

### Automation

| Tool | Parameters | Result |
|---|---|---|
| `get_auto_responses` | – | rules |
| `set_auto_responses` | `rules`: `[{name, pattern, kind?, response: {data, format?, checksum?, line_ending?}, session?, delay_ms?, use_captures?, enabled?, id?}]` (replaces all) | – |
| `start_bridge` / `stop_bridge` / `list_bridges` | `a`, `b`, `bidirectional?` / `id` / – | bridge id / – / bridges |
| `run_script` | `code`, `session?`, `name?`, `timeout_ms?`, `wait?` (true) | log lines, passed/failed, error |
| `stop_script` | `run_id` | – |
| `list_decoders` | – | decoders |
| `decode` | `decoder`, and `data_hex?` or `data_base64?` or `session?` + `seq?` | summary + fields |

See [scripting.md](scripting.md) for the script API.

### Settings, templates, plugins

| Tool | Parameters | Result |
|---|---|---|
| `get_settings` | – | settings (same keys as the app) |
| `update_settings` | `patch` (e.g. `{"theme": "dark"}`; not `mcpEnabled`/`mcpPort`) | new settings |
| `list_templates` / `get_template` | – / `id` | templates / full workspace |
| `list_plugins` / `reload_plugins` | – | plugins |

## Troubleshooting

- **"port 47820 is already in use"**: another program uses the port. Quit PortLab,
  set `"mcpPort"` to a free port in `<data folder>/settings.json`, start PortLab again
  and update the URL in HTTP client configs (stdio clients find the new port by themselves).
- **The assistant opens ports but nothing shows in PortLab**: it is running headless
  (`get_status` says `mode: headless`). Turn AI control on in the app, then restart the
  assistant (or use `--connect` to make this an error).
- **401 Unauthorized** over HTTP: the token is wrong or was regenerated. Copy it again.
- **`portBusy`**: another program (or another PortLab) has the port open.

---

# Điều khiển bằng AI (MCP)

PortLab có sẵn một máy chủ [Model Context Protocol](https://modelcontextprotocol.io)
(MCP) — chuẩn chung để các trợ lý AI như **Claude Desktop, Claude Code, Cursor, VS Code
(Copilot)** dùng công cụ. Trợ lý có thể liệt kê cổng serial, mở kết nối, gửi lệnh, đọc
phản hồi rồi đóng cổng, ngay trong cửa sổ PortLab bạn đang xem.

Câu lệnh mẫu:

- "Kết nối ESP32 của tôi và đọc phiên bản firmware."
- "Mở COM5 tốc độ 9600, gửi `AT+CSQ` và cho tôi biết chất lượng sóng."
- "Đọc thanh ghi holding 0–9 của Modbus slave 1 trên /dev/ttyUSB0 và giải mã phản hồi."
- "Mở TCP server cổng 5000 và cho tôi biết thiết bị gửi gì khi kết nối."
- "Đứng giữa phần mềm của tôi và /dev/ttyUSB0 (`open_serial_proxy`) rồi giải thích giao thức hai bên trao đổi."

## Bật tính năng

Mặc định **tắt**.

1. Mở **Cài đặt → Điều khiển bằng AI (MCP)** (hoặc `Ctrl/Cmd+K` → "AI").
2. Bật lên. PortLab chạy máy chủ cục bộ `http://127.0.0.1:47820/mcp` và tạo mã truy cập ngẫu nhiên.
3. Sao chép đoạn cấu hình cho trợ lý của bạn ngay trên trang đó (đường dẫn và mã đã
   được điền sẵn), rồi khởi động lại trợ lý.

Khi đang bật, thanh công cụ hiện biểu tượng AI kèm số trợ lý đang kết nối; bấm vào để xem
từng lệnh AI gọi. Các kết nối do AI mở hiện thành tab bình thường, có nhãn AI.

## Kết nối trợ lý

**1. stdio (khuyên dùng).** Trợ lý chạy `portlab mcp`. Nếu PortLab đang mở và đã bật AI,
`portlab mcp` chuyển mọi lệnh tới ứng dụng (không cần ghi mã truy cập vào cấu hình). Nếu
ứng dụng không chạy, nó tự chạy lõi PortLab không cửa sổ.

**2. HTTP.** Kết nối thẳng tới `http://127.0.0.1:47820/mcp` với header
`Authorization: Bearer <mã>`.

Thay `<exe>` bằng đường dẫn hiển thị trong Cài đặt (macOS:
`/Applications/PortLab.app/Contents/MacOS/portlab`, Windows:
`C:\Users\<bạn>\AppData\Local\PortLab\portlab.exe`, Linux: `/usr/bin/portlab`).

- **Claude Desktop** (`claude_desktop_config.json`) và **Cursor** (`~/.cursor/mcp.json`):
  `{"mcpServers": {"portlab": {"command": "<exe>", "args": ["mcp"]}}}`
- **Claude Code**: `claude mcp add portlab -- "<exe>" mcp`
  hoặc `claude mcp add --transport http portlab http://127.0.0.1:47820/mcp --header "Authorization: Bearer <mã>"`
- **VS Code** (`.vscode/mcp.json`): `{"servers": {"portlab": {"type": "stdio", "command": "<exe>", "args": ["mcp"]}}}`

Tuỳ chọn dòng lệnh: `--connect` (bắt buộc dùng ứng dụng đang chạy), `--headless` (luôn chạy
riêng, không cửa sổ — hợp cho CI), `--data-dir <thư mục>`.

## Bảo mật

- **Tắt mặc định**; chỉ lắng nghe trên `127.0.0.1` (máy khác trong mạng không truy cập được).
- Mọi yêu cầu HTTP cần **mã truy cập** ngẫu nhiên 256-bit (lưu ở `<thư mục dữ liệu>/mcp-token`,
  chỉ tài khoản của bạn đọc được). Lộ mã thì bấm **Tạo mã mới**.
- Trang web lạ không gọi được (kiểm tra Origin/Host, chống DNS rebinding).
- **AI không thể tự thay đổi quyền truy cập**: `update_settings` từ chối `mcpEnabled`, `mcpPort`.

Khi đã kết nối, trợ lý **có thể**: mở/đóng cổng và kết nối mạng (kể cả mở cổng lắng nghe),
**gửi dữ liệu tới phần cứng**, bật/tắt DTR/RTS (có thể reset bo mạch), **chạy script
kiểm thử**, **ghi file** qua `export_log`/`start_file_log`, đọc file để gửi qua `send_file`,
đổi cài đặt (trừ phần AI) và luật tự động trả lời. Chỉ kết nối trợ lý bạn tin tưởng.

Danh sách công cụ đầy đủ: xem phần *Tool reference* ở trên.

## Xử lý sự cố

- **"port 47820 is already in use"**: chương trình khác đang dùng cổng — thoát PortLab, sửa
  `"mcpPort"` trong `<thư mục dữ liệu>/settings.json` thành cổng trống rồi mở lại PortLab.
- **AI mở cổng nhưng PortLab không hiện gì**: nó đang chạy riêng (`get_status` trả về
  `mode: headless`). Bật AI trong ứng dụng rồi khởi động lại trợ lý.
- **`portBusy`**: chương trình khác đang giữ cổng serial.
