<div align="center">

# PortLab

**An open-source serial + TCP/UDP terminal — plug in, press Connect, and every power tool is there when you need it.**

[![CI](https://github.com/trungdoanhong/PortLab/actions/workflows/ci.yml/badge.svg)](https://github.com/trungdoanhong/PortLab/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/trungdoanhong/PortLab)](https://github.com/trungdoanhong/PortLab/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

macOS · Windows · Linux &nbsp;|&nbsp; [Tiếng Việt](README.vi.md) · **English**

![PortLab window](docs/images/screenshot.png)

</div>

## Why PortLab?

Most serial terminals are either bare-bones or make you fill in a dozen fields
before you see the first byte. PortLab opens on **one simple screen**: pick a
device → **Connect**. The baud rate is detected for you, devices have readable
names ("ESP32 (CP2102)" instead of `/dev/cu.usbserial-0001`), and errors are
explained in plain language ("The port is being used by another application…").
When you need more, every advanced tool is one **Ctrl/Cmd+K** away.

## Features

**Works out of the box**
- Device list with friendly names and USB chip (CH340, CP210x, FTDI, PL2303, CDC-ACM), updated live on plug/unplug
- Baud-rate auto-detection; settings remembered per device
- Plain-language error messages with hints on how to fix them
- Serial, TCP client (auto-reconnect), TCP server (multiple clients), UDP — one tab per connection

**Viewing and sending**
- ASCII, HEX or both side by side; absolute / delta timestamps; ANSI colours
- Search and highlight by text, regex or hex sequence (with `??` wildcards)
- Send ASCII / HEX / escaped text (`\r \n \xNN`) with automatic checksums (CRC-16 Modbus, CRC-16 CCITT, CRC-32, XOR, SUM, LRC) and line endings
- Repeat sending on an interval; send whole files
- Log to `.txt`, `.csv` or raw `.bin`

**Panels (added on demand, freely dockable)**
- Macros on F1–F12
- Statistics and a live chart
- Protocol decoders: Modbus RTU, Modbus TCP, NMEA 0183, plus custom decoders
- Pattern-based auto-responses (e.g. receive `PING` → reply `PONG`)
- JavaScript test scripts
- Serial ↔ TCP/UDP bridges
- Monitor a serial link: sit between a program and a device (virtual port; com0com on Windows) or tap both lines with two adapters — see who sends what ([docs/monitor.md](docs/monitor.md))
- Share a port over the network: expose a COM port as a TCP server/client (optional RFC 2217), or create a virtual COM port backed by a remote device server; any session can start automatically when PortLab opens ([docs/sharing.md](docs/sharing.md))
- Modem signals DTR/RTS/CTS/DSR/CD/RI

**Make it yours**
- **Ctrl/Cmd+K** command palette for every action
- Workspaces (`.portlab.json`) save connections, macros, rules and layout; built-in templates for AT modems, Modbus RTU, NMEA GPS, IoT TCP server, UDP broadcast
- Plugins add decoders, templates and scripts
- Light/dark themes, Vietnamese and English
- Automatic updates

## Download and install

Get the latest version from **[Releases](https://github.com/trungdoanhong/PortLab/releases/latest)**.

| OS | File | Notes |
|---|---|---|
| macOS 10.15+ (Apple Silicon & Intel) | `PortLab_<version>_universal.dmg` | Open it and drag PortLab to Applications |
| Windows 10/11 (x64) | `PortLab_<version>_x64-setup.exe` (recommended) or `.msi` | The `-setup.exe` needs no admin rights |
| Linux x64 | `.AppImage`, `.deb` (Ubuntu/Debian), `.rpm` (Fedora/openSUSE) | See port permissions below |

### macOS: "cannot be opened because the developer cannot be verified"

If a release is not signed and notarized by Apple, Gatekeeper blocks the first launch:

1. Try to open PortLab once (it will be blocked), then go to **System Settings → Privacy & Security**.
2. Scroll down, click **Open Anyway** next to the PortLab message and confirm with your password.

If macOS says *"PortLab is damaged"*, run this and open it again:

```bash
xattr -dr com.apple.quarantine /Applications/PortLab.app
```

### Windows: USB-serial drivers and SmartScreen

- **CH340 / CH341 / CH9102** (many Arduino Nano clones, cheap ESP8266/ESP32 boards): Windows 10/11 usually installs the driver through Windows Update. If the device shows a yellow warning in *Device Manager*, install **CH341SER** from WCH's official site.
- **CP210x** (ESP32-DevKitC, NodeMCU…): install the **CP210x USB to UART Bridge VCP Driver** from Silicon Labs.
- **FTDI**: FTDI's VCP driver (normally delivered by Windows Update).
- If SmartScreen shows *"Windows protected your PC"* for an unsigned build: click **More info → Run anyway**.

### Linux: serial port permissions

Your user usually needs to be in the `dialout` group (Arch Linux: `uucp`) to open `/dev/ttyUSB*` and `/dev/ttyACM*`:

```bash
sudo usermod -aG dialout $USER
# log out and back in (or reboot) for it to take effect
```

AppImage: `chmod +x PortLab_*.AppImage` and run it. Ubuntu 22.04+ may need `sudo apt install libfuse2` (24.04: `libfuse2t64`).
If `brltty` grabs your CH340 port on Ubuntu, remove it: `sudo apt remove brltty`.

## Quick start in 3 steps

1. **Plug in your device** (Arduino, ESP32, GPS module, USB-RS485 adapter…) and open PortLab.
2. **Pick the device** from the list — PortLab shows a readable name and the USB chip.
3. **Press Connect.** The baud rate is detected automatically and data appears in the log right away. Type in the send box at the bottom and press Enter.

Network device? Choose **TCP client**, **TCP server** or **UDP** on the start screen and enter the address and port.
Everything else: press **Ctrl+K** (macOS: **Cmd+K**) and type what you want to do.

**AI control (MCP)**
- Let AI assistants (Claude Desktop, Claude Code, Cursor, VS Code) operate PortLab: list ports, connect, send commands and read replies in the window you are watching
- Off by default; localhost only, token-protected; also runs headless for CI (`portlab mcp --headless`)
- Setup: Settings → AI control (MCP) → copy the snippet. Details: **[docs/mcp.md](docs/mcp.md)**

Full guide: **[docs/user-guide.en.md](docs/user-guide.en.md)**.

## Documentation

| Document | Contents |
|---|---|
| [User guide](docs/user-guide.en.md) · [Tiếng Việt](docs/user-guide.md) | Connecting, sending/receiving, macros, workspaces, panels, troubleshooting |
| [Test scripts](docs/scripting.md) | JavaScript API for automated scripts |
| [Plugins](docs/plugins.md) | Plugin format: decoders, templates, scripts |
| [AI control (MCP)](docs/mcp.md) | Connecting AI assistants, security, tool reference |
| [Development](docs/development.md) | Setup, running, tests, the `vdev` virtual device |
| [Releasing](docs/release.md) | Versioning, code signing, auto-updates |
| [Architecture](ARCHITECTURE.md) | How the code is organised |
| [Changelog](CHANGELOG.md) | Changes per version |

## Build from source

You need **Node.js 22+**, **Rust stable** and Tauri's system libraries (see [docs/development.md](docs/development.md)).

```bash
git clone https://github.com/trungdoanhong/PortLab.git
cd portlab
npm install
npm run tauri dev      # run the development build
npm run tauri build    # installers in target/release/bundle/
```

No hardware? Use the bundled virtual device:

```bash
cargo run -p portlab-virtual-device -- pty --mode at    # macOS/Linux: prints a virtual port path
cargo run -p portlab-virtual-device -- tcp-server --port 5020 --mode modbus-tcp
```

## Contributing

All contributions are welcome — bug reports, ideas, translations, templates, plugins and code.
Read [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md).
Report security issues as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE) © 2026 PortLab contributors
