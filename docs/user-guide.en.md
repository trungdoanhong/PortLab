# PortLab user guide

*[Tiếng Việt](user-guide.md)*

PortLab follows one rule: **a simple first screen, power tools on demand**.
Pick a device and press Connect. Everything else (macros, decoders, scripts,
bridges…) lives in the **command palette, Ctrl+K** (macOS: **Cmd+K**) and the
**+ Add panel** button.

Contents

1. [Connect a COM (serial) device](#1-connect-a-com-serial-device)
2. [Network modes: TCP client, TCP server, UDP](#2-network-modes-tcp-client-tcp-server-udp)
3. [Reading the log](#3-reading-the-log)
4. [Sending data](#4-sending-data)
5. [Macros](#5-macros)
6. [Workspaces and templates](#6-workspaces-and-templates)
7. [Panels](#7-panels)
8. [Auto-responses](#8-auto-responses)
9. [Test scripts](#9-test-scripts)
10. [Bridges](#10-bridges)
11. [Logging to a file](#11-logging-to-a-file)
12. [Settings](#12-settings)
13. [Keyboard shortcuts](#13-keyboard-shortcuts)
14. [Troubleshooting by error message](#14-troubleshooting-by-error-message)
15. [Testing without hardware](#15-testing-without-hardware)
16. [Monitoring a serial link](#16-monitoring-a-serial-link)
17. [Sharing a port over the network](#17-sharing-a-port-over-the-network)

---

## 1. Connect a COM (serial) device

1. Plug in the device. The list on the start screen updates when devices are plugged in or removed.
2. Each entry shows a **readable name** (e.g. `ESP32 (CP2102)`, `Arduino Uno`,
   `USB Serial (CH340)`), the **USB chip** and the OS port name
   (`COM3`, `/dev/cu.usbserial-0001`, `/dev/ttyUSB0`).
3. Select the device and press **Connect**.

**Automatic baud rate.** On the first connection PortLab tries common rates
(115200, 9600, 57600, 38400, 19200, 230400, 460800, 921600, …) and picks the one
that produces the most readable text. Devices that stay silent until asked
(Modbus, many AT modems) may not be detected — choose the rate manually then.

**Detailed settings.** Open the connection's advanced settings to set:

| Option | Default | Notes |
|---|---|---|
| Baud | auto | 300 – 4,000,000 depending on the chip |
| Data bits | 8 | 5–8 |
| Parity | None | None / Odd / Even |
| Stop bits | 1 | 1 or 2 |
| Flow control | None | None / Software (XON/XOFF) / Hardware (RTS/CTS) |
| Initial DTR / RTS | driver default | Set on or off right after opening |

The familiar `9600 8N1` means 9600 baud, 8 data bits, no parity, 1 stop bit.

**Settings are remembered per device** (by VID/PID/serial number), so next time —
even if Windows assigns a different COM number — you just press Connect.

**Framing.** Received bytes are grouped into "frames" (one line in the log):

- *Silence timeout* (default 20 ms): a frame ends when no byte arrives for N ms.
- *Delimiter*: e.g. `\n` for line-based devices.
- *Fixed length*: every frame is exactly N bytes.
- *None*: every read becomes a frame.

> **ESP32/Arduino resets when you connect?** Many boards use DTR/RTS for reset.
> That is normal. To avoid it, set DTR and RTS off in the advanced settings.

**Naming a device.** Hover a device card and click ✎ to give it a name you will
recognise ("Bench PLC", "GPS on roof") and an optional note. The name becomes the
card title and the tab name, and an AI assistant sees it too (MCP `list_ports`).
- Adapters with a USB serial number (CP2102, FTDI, most boards) keep their name on
  any port, even when Windows gives them another COM number.
- Adapters without one (most CH340) are recognised by model **and** port: if you
  move them to another USB socket, name them again.
- Clear the name and save, or click *Remove name*, to remove it.

## 2. Network modes: TCP client, TCP server, UDP

On the start screen, pick a network connection type:

**TCP client** — PortLab connects to a device or server.
Enter the *host* (IP or name) and *port*. If the connection drops, PortLab
reconnects automatically (every 2 s by default; can be turned off). The connect
timeout is 5 s.

**TCP server** — PortLab listens and devices connect to it.
Enter the *bind address* and *port*:
- `127.0.0.1`: only programs on this computer can connect.
- `0.0.0.0`: any device on your LAN can connect (the OS may ask for a firewall permission).

Each connected client appears in the log with its `ip:port`. When sending you
can target **all clients** or **one client**.

**UDP** — send and receive datagrams.
- *Local port*: where PortLab listens (`0` = let the OS choose).
- *Remote host/port*: where your sends go.
- *Broadcast*: enable to send to `255.255.255.255` or your LAN's broadcast address.

Every received datagram is tagged with its sender, and you can reply to that sender.

## 3. Reading the log

Each connection has its own tab. The log shows frames in time order, with **TX**
(what you sent) and **RX** (what you received) in different colours.

- **View mode**: `ASCII`, `HEX` or `Both` (hex on the left, text on the right).
  Non-printable bytes are shown as `\r`, `\n`, `\x00`.
- **Timestamps**: *absolute* (`10:21:04.561`), *delta* from the previous frame
  (handy for measuring response times), or *off*.
- **ANSI colours**: coloured output (ESP-IDF, Zephyr, Linux shells) is rendered in colour.
- **Search**: by text, regex or hex sequence (`0D 0A`, `01 03 ?? ??` where `??`
  matches any byte). Optionally only TX or only RX.
- **Highlights**: colour rules (e.g. `ERROR` red, `OK` green). Saved in the workspace.
- **Auto-scroll**: follows new data; scroll up to inspect, scroll back to the bottom to resume.
- **Clear**: clears the view only; a running file log is not affected.

PortLab keeps the latest 100,000 frames per connection in memory (configurable in Settings).

## 4. Sending data

The send box sits under the log. Type and press **Enter**.

| Format | Example | Result |
|---|---|---|
| ASCII | `AT+GMR` | The text as typed (UTF-8) |
| HEX | `01 03 00 00 00 0A` or `0x01,0x03` | Spaces, commas and `0x` prefixes are ignored |
| Escaped | `AT\r\n`, `\x1B[0m`, `°` | Supports `\r \n \t \\ \0 \xNN \uNNNN` |

**Line ending**: None / CR / LF / CR+LF — appended after the data (and after the checksum).

**Checksum** (computed over the encoded data, appended at the end):

| Type | Size | Byte order |
|---|---|---|
| CRC-16/MODBUS | 2 bytes | low byte first |
| CRC-16/CCITT-FALSE | 2 bytes | high byte first |
| CRC-32 | 4 bytes | low byte first |
| XOR-8, SUM-8, LRC (Modbus ASCII) | 1 byte | — |

Example: enter `01 03 00 00 00 0A` in HEX mode with CRC-16/MODBUS → sends `01 03 00 00 00 0A C5 CD`.

**Repeat**: set an interval (ms) and a count (empty = until stopped).

**Send file**: pick a file, a chunk size (default 256 bytes) and a delay between
chunks — useful for devices with small buffers.

**History**: use the up/down arrows in the send box to recall previous sends.

## 5. Macros

A macro is a named send, optionally bound to **F1–F12**.

1. Add the **Macros** panel (**+ Add panel**, or Ctrl/Cmd+K → "Macros").
2. Click **Add**, give it a name, enter the payload with format/checksum/line ending as in the send box.
3. Optionally assign F1–F12. Set a *repeat interval* to start a repeating send with one click.

Macros are saved in the workspace, so every project has its own set.

## 6. Workspaces and templates

A **workspace** (`.portlab.json` file) stores your whole setup: connections (and
whether they connect automatically on open), macros, highlight rules,
auto-responses, decoders and the panel layout.

- **Save**: Ctrl/Cmd+S or Ctrl/Cmd+K → "Save workspace".
- **Open**: Ctrl/Cmd+O, or drop a `.portlab.json` file on the window.
- The last workspace is reopened when PortLab starts.
- For serial connections the workspace remembers the *device* (VID/PID/serial
  number), not just the port name, so it still finds the device when the COM number changes.
- Files are plain JSON — commit them to Git and share them with your team.

**Templates** are ready-made workspaces, opened from the template gallery (Ctrl/Cmd+K → "Templates"):

| Template | For |
|---|---|
| AT modem | ESP-AT, SIM800, 4G modules — AT macros, OK/ERROR highlighting |
| Modbus RTU | RS-485 9600 8N1 — sample FC01–FC06 requests with automatic CRC, frame decoding |
| NMEA GPS | GPS modules at 9600 — GGA/RMC decoding and highlighting |
| IoT TCP server | Listens on port 5000, line framing, auto-replies `PING` → `PONG` |
| UDP broadcast | Discover devices on the LAN via port 5005 |

Plugins can add more templates (see [plugins.md](plugins.md)).

## 7. Panels

Add panels when you need them via **+ Add panel** or the Ctrl/Cmd+K palette.
Drag them to dock side by side, stack them as tabs, or float them. The layout is
saved in the workspace.

| Panel | What it does |
|---|---|
| Macros | Quick-send buttons, F1–F12 |
| Statistics | TX/RX bytes and frames, rates (bytes/s), error count |
| Chart | Live plot of numbers extracted from received data (e.g. `temp=25.3`) |
| Decoder | Protocol breakdown per frame: Modbus RTU, Modbus TCP, NMEA 0183, or custom/plugin decoders. Invalid fields (e.g. bad CRC) are marked red |
| Auto-responses | See [section 8](#8-auto-responses) |
| Scripts | See [section 9](#9-test-scripts) |
| Bridges | See [section 10](#10-bridges) |
| Signals | Toggle DTR, RTS; watch CTS, DSR, CD, RI; send BREAK |

## 8. Auto-responses

Automatically reply when received data matches a pattern — to simulate a device
or answer keep-alives.

1. Add the **Auto-responses** panel → **Add rule**.
2. **Pattern**: text, regex or hex. **Response**: payload + format/checksum/line ending.
3. Optional: a delay before replying; apply to one connection or all.

Examples:

| Pattern | Kind | Response |
|---|---|---|
| `PING` | text | `PONG\r\n` |
| `^GET (\w+)` | regex (enable *use captures*) | `VALUE $1=42\r\n` |
| `01 03 ?? ?? 00 01` | hex | `01 03 02 00 2A` + CRC-16/MODBUS |

Each time a rule fires it is flagged in the panel so you can see which rule ran.

## 9. Test scripts

JavaScript test scripts automate test sequences: send commands, wait for replies,
check results. Scripts run in a sandbox (no file or network access) with a time limit.

```js
// Check an AT modem
send("AT", { lineEnding: "crlf" });
const reply = waitFor("OK", { timeout: 2000 });
expect(reply.includes("OK"), "Modem answers OK");

send("AT+CSQ", { lineEnding: "crlf" });
const csq = waitFor("\\+CSQ: (\\d+)", { kind: "regex" });
log("Signal:", csq);
```

Results show passed/failed checks and the run time. Full API reference:
**[scripting.md](scripting.md)**.

## 10. Bridges

A bridge forwards data between two open connections. Example — put a serial
device on the network:

1. Open a serial connection to the device.
2. Open a **TCP server** connection on port `5000` (bind `0.0.0.0` if other computers need access).
3. Add the **Bridges** panel, pick both connections, choose *bidirectional* or *one-way*, press **Start**.

Any program connecting to TCP port 5000 now talks straight to the serial device.
The panel shows bytes forwarded in each direction. A bridge stops (and tells you
why) when either connection closes.

## 11. Logging to a file

- **Continuous logging**: Ctrl/Cmd+K → "Start logging", choose a file and format.
  A recording indicator appears on the tab.
- **Export the current log**: Ctrl/Cmd+K → "Export log".

| Format | Contents |
|---|---|
| `.txt` | `2026-12-02 10:21:04.561 RX  AT version:2.4.0` — human-readable, odd bytes escaped |
| `.csv` | `ts_iso,dir,peer,hex,ascii` — open in Excel/LibreOffice, analyse with Python |
| `.bin` | Raw RX bytes only, concatenated — for firmware dumps, images, binary data |

## 12. Settings

- **Appearance**: System / Light / Dark; log font size.
- **Language**: English (default) / Tiếng Việt.
- **Frames kept in memory** per connection (default 100,000).
- Default **framing** and **view** for new connections.
- **Check for updates**: PortLab checks GitHub for a new version on start and asks
  before installing. Turn it off if you prefer.
- **Plugins**: open the plugins folder, reload plugins (see [plugins.md](plugins.md)).

## 13. Keyboard shortcuts

On macOS use **Cmd** instead of **Ctrl**. The palette shows the shortcut next to each command.

| Keys | Action |
|---|---|
| **Ctrl+K** | Open the command palette — type to find any action |
| **Enter** | Send the contents of the send box |
| **↑ / ↓** (in the send box) | Send history |
| **F1 – F12** | Run the matching macro |
| **Ctrl+F** | Search the log |
| **Ctrl+L** | Clear the current tab's log |
| **Ctrl+T** | New connection |
| **Ctrl+W** | Close the current tab |
| **Ctrl+S** | Save workspace |
| **Ctrl+O** | Open workspace |
| **Esc** | Close the palette / dialog |

## 14. Troubleshooting by error message

PortLab explains errors in plain language. Common causes and fixes:

### "The port is being used by another application"
Another program has the port open: Arduino IDE (Serial Monitor), PlatformIO,
Cura, another PortLab window, `screen`/`minicom`… Close it and connect again.
On Windows you may need to unplug and replug the device.

### "Permission denied"
- **Linux**: add yourself to the `dialout` group (`sudo usermod -aG dialout $USER`, then log in again).
  Arch uses `uucp`. If a CH340 device disappears right after plugging in on Ubuntu, remove `brltty`.
- **macOS**: check *System Settings → Privacy & Security* in case a new USB accessory was blocked.
- **Windows**: a service may be holding the port; reboot if it persists.

### "Device not found" / the device is not in the list
- Use a USB cable **with data lines** (many cables are charge-only).
- Install the driver: CH340/CH341 (WCH), CP210x (Silicon Labs), FTDI — see the [README](../README.md#windows-usb-serial-drivers-and-smartscreen).
- macOS: devices appear as `/dev/cu.*`; some older CH340 chips need WCH's driver.
- Linux: run `dmesg | tail` after plugging in to see whether the device is recognised.

### "The device was disconnected"
The device was unplugged, reset or lost power. PortLab switches to *reconnecting*
and reopens the port when the device comes back. If it keeps happening: try
another cable, another USB port (avoid unpowered hubs), or a stronger power supply.

### "Connection refused"
(TCP client) A machine exists at that address but nothing listens on that port.
Check the port number, that the device/server is running, and the firewall on the target.

### "Timed out"
No answer in time: wrong IP, device not on the network, firewall, or (during baud
detection) the device sent nothing. For baud detection, make the device talk
(e.g. reset the board) or pick the rate manually.

### "Address already in use"
(TCP server / UDP) Another program already listens on that port. Choose another
port or close the other program. On macOS/Linux: `lsof -i :5000` shows who uses it.

### "Host unreachable"
There is no network route to that address: wrong subnet, a different Wi-Fi, VPN. Check with `ping`.

### "Invalid configuration"
A value is not supported (baud rate beyond the chip, port 0…). Review the connection settings.

### "Invalid input"
The send payload has an error: non-hex characters or an odd number of digits in
HEX mode, or a bad escape (`\x` needs exactly two hex digits). The message points
to the position.

### "Script error"
Syntax error, an uncaught exception, or a `waitFor` timeout. The Scripts panel log shows the line.

### The log is full of garbage (`�`, `ÿ`, random symbols)
Wrong baud rate — use auto-detection or try common rates. It can also be wrong
parity/data bits (e.g. a device using 7E1).

### No data at all
- Check that TX/RX are crossed correctly (adapter TX → device RX and vice versa) and that GND is shared.
- Devices that only answer when asked (Modbus, AT): send a command first.
- The device may need DTR/RTS on (some CDC-ACM boards only send while DTR is set).
- RS-485: check A/B wiring, termination and the slave address.

### Still stuck?
Open an [issue](https://github.com/trungdoanhong/PortLab/issues/new/choose) with your
PortLab version, OS, USB chip and the application log:

| OS | Application log folder |
|---|---|
| macOS | `~/Library/Logs/io.github.portlab.app/` |
| Windows | `%LOCALAPPDATA%\io.github.portlab.app\logs\` |
| Linux | `~/.local/share/io.github.portlab.app/logs/` |

## 15. Testing without hardware

The PortLab source includes `vdev`, a tool that creates virtual devices — AT
modem, Modbus slave, NMEA GPS, high-rate data stream… — on a virtual serial port
(macOS/Linux) or over TCP/UDP. See [development.md](development.md#virtual-devices-vdev).

## 16. Monitoring a serial link

**Start → Monitor** (or Ctrl/Cmd+K → *New monitor…*) puts PortLab in the middle of a serial
link so you can see what a program and a device say to each other.

- **Between a program and a device**: the program opens a virtual port, PortLab forwards
  everything to the real port. On macOS/Linux PortLab creates the port (`/tmp/portlab-…`,
  shown in the header with a copy button); on Windows install
  [com0com](https://sourceforge.net/projects/com0com/) once and pick its partner port. You
  can inject bytes into either side (*Send to Device* / *Send to App*).
- **Hardware tap (2 adapters)**: two USB-UART adapters listen on the two lines (RX + GND
  only). Read-only, no effect on the link.

Each frame is tagged with its route (`App → Device`, `Device → App`) in two colors, with
delta timestamps; Find (Ctrl/Cmd+F) can filter by side, and the decoder panel labels the
side of every frame. Setup steps, wiring diagrams, latency notes and troubleshooting:
**[monitor.md](monitor.md)**.

## 17. Sharing a port over the network

**Start → Share** carries a serial link over TCP:

- **Share a COM port on the network**: a device on this computer becomes reachable from others —
  PortLab listens as a TCP server (default port 5000, all networks or this computer only) or
  connects out to a server. Every client sees what the device sends and can write to it.
- **Virtual COM port from the network**: PortLab creates a virtual port
  (`/tmp/portlab-net-<host>-<port>` on macOS/Linux, a com0com pair on Windows) connected to a
  remote device server (Moxa, USR…) or another PortLab, so programs that only know COM ports
  can reach it.

Optional **RFC 2217** lets the network side change the baud rate and DTR/RTS. Frames show who
sent them (`192.168.1.20:51734 → Device`); the send bar picks the device, one client or all
clients. A TCP server has no password or encryption — prefer *This computer only* with an SSH
tunnel or VPN. Any session can also **start automatically when PortLab opens** (⋯ menu, or
Settings → Startup). Full guide: **[sharing.md](sharing.md)**.
