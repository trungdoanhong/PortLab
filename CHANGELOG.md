# Changelog

All notable changes to PortLab are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
project uses [Semantic Versioning](https://semver.org/).

The release workflow copies the section matching the tag (e.g. `## [1.0.0]`) into
the GitHub release notes, so keep the heading format.

## [Unreleased]

## [1.2.2] - 2026-12-02

### Fixed

- Macros, highlight rules, auto-responses, decoders and the panel layout are no longer lost when
  PortLab restarts (including the restart after an automatic update): the current workspace is
  saved automatically to the data folder about a second after every change and restored on
  start. A named `.portlab.json` file is remembered too and shown as unsaved when it differs.

## [1.2.1] - 2026-12-02

### Fixed

- Settings and the command palette can be opened from the start screen: their buttons were only
  in the tab bar, which is hidden until a connection is open.

## [1.2.0] - 2026-12-02

### Added

- **Port sharing**: a fourth tab on the start screen, **Share** (Ctrl/Cmd+K → *Share a COM
  port…* / *Virtual COM from network…*). *Share a COM port on the network*: expose a real
  serial port as a TCP server (all networks or this computer only, max clients) or by
  connecting out to a TCP server, like ser2net. *Virtual COM port from the network*: PortLab
  creates a virtual port (`/tmp/portlab-net-<host>-<port>` on macOS/Linux, a com0com pair on
  Windows) connected to a remote device server (Moxa, USR, ESP-Link, another PortLab) or
  accepting connections. Optional **RFC 2217** so the network side can change the baud rate,
  format and DTR/RTS; changes appear as notices. Share sessions show every frame's route
  (`192.168.1.20:51734 → Device`, one color per peer), a header chip with copy buttons for the
  virtual path and the network address, a send target per peer or all clients, and a Find
  filter by sender. Guide: [docs/sharing.md](docs/sharing.md).
- **Startup sessions**: any session (shares, monitors, serial ports…) can open automatically
  when PortLab starts — tick it when starting a share or in a session's ⋯ menu; manage them in
  **Settings → Startup**.

## [1.1.0] - 2026-12-02

First public release with signed automatic updates: future versions install from
**Settings → Check for updates** (or the notice that appears on start).

### Changed

- **Text view is the new default**: the terminal area renders the stream like a real
  terminal screen — real line breaks, carriage-return overwrite (progress bars), backspace,
  tabs and ANSI colors kept across frames — without timestamps, direction arrows or `\r\n`
  markers. The per-frame log is still one click away (ASCII / HEX / Both).

### Fixed

- CI: a Windows-only test expectation for refused localhost connections.

### Added

- **Device names**: name a port's device ("Bench PLC") with an optional note from the start
  screen (✎ on a device card) so you recognise it next time. Names follow devices that have a
  USB serial number across ports/COM numbers; others are matched by model and port. Shown as
  card title and tab name; available to AI assistants (`list_ports`, new `set_port_alias` tool).

- **Monitor**: a third tab on the start screen (Ctrl/Cmd+K → *New monitor…*) puts PortLab
  in the middle of a serial link. *Between a program and a device*: the program opens a
  virtual port (created by PortLab on macOS/Linux, a com0com pair on Windows, with
  step-by-step setup help) and PortLab forwards to the real port, optionally following the
  program's baud rate and signals; you can inject bytes into either side. *Hardware tap*:
  two RX-only USB-UART adapters, read-only. Frames are tagged `App → Device` /
  `Device → App` in two stable colors with delta timestamps; Find filters by side; the
  header shows the virtual port path (copy button) and line-change notices; the decoder
  panel labels and filters sides. Guide: [docs/monitor.md](docs/monitor.md).
- **AI control (MCP)**: a built-in [Model Context Protocol](https://modelcontextprotocol.io)
  server lets AI assistants (Claude Desktop, Claude Code, Cursor, VS Code) operate PortLab:
  list ports, open serial/TCP/UDP sessions, `send_and_wait` for replies, read logs with
  cursors, run scripts, decode frames and more (46 tools). Off by default; turn it on in
  Settings → AI control (MCP). Streamable HTTP on `127.0.0.1` with a bearer token, plus
  `portlab mcp` (stdio) which drives the running app or runs headless (`--headless`,
  `--connect`). An AI cannot change the MCP settings. Tool calls appear live in the app.
  See [docs/mcp.md](docs/mcp.md).
- `portlab --version`.
- New crate `crates/portlab-mcp` with a stand-alone `portlab-mcp` binary for servers and CI.

## [1.0.0] - 2026-12-02

First public release.

### Added

- **Simple start screen**: pick a device and press Connect. Friendly device names
  ("ESP32 (CP2102)", "Arduino Uno", "USB Serial (CH340)"), hot-plug detection,
  automatic baud-rate detection and plain-language error messages in English (default)
  and Vietnamese.
- **Connections**: serial ports, TCP client (auto-reconnect), TCP server (multiple
  clients) and UDP, each in its own tab.
- **Log view**: ASCII, HEX or both side by side; absolute / delta timestamps;
  TX/RX colouring; search and highlight rules (text, regex, hex with `??`
  wildcards); ANSI colours; configurable framing (timeout, delimiter, fixed length).
- **Sending**: ASCII, HEX or escaped text (`\r \n \xNN`), checksums
  (CRC-16/MODBUS, CRC-16/CCITT, CRC-32, XOR, SUM8, LRC), line endings, repeat
  sending and sending files in chunks.
- **Logging**: record to `.txt`, `.csv` or raw `.bin`; export the current log.
- **Panels** (dockable, added on demand): macros on F1–F12, statistics, live chart,
  protocol decoders (Modbus RTU, Modbus TCP, NMEA 0183, custom), auto-responses,
  JavaScript test scripts, serial ↔ TCP/UDP bridges, modem signals (DTR/RTS/CTS/DSR/CD/RI).
- **Command palette** (Ctrl/Cmd+K) for every action.
- **Workspaces** (`.portlab.json`) that save sessions, macros, highlights,
  auto-responses, decoders and the panel layout; built-in templates.
- **Plugins** that add decoders, templates and scripts.
- Light and dark themes; Vietnamese (default) and English UI.
- In-app updates from GitHub releases (signed).
- `vdev` virtual device tool for testing without hardware (PTY serial, TCP, UDP;
  echo, AT modem, Modbus RTU/TCP slave, NMEA GPS, throughput stream).

[Unreleased]: https://github.com/trungdoanhong/PortLab/compare/v1.2.2...HEAD
[1.2.2]: https://github.com/trungdoanhong/PortLab/compare/v1.2.1...v1.2.2
[1.2.1]: https://github.com/trungdoanhong/PortLab/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/trungdoanhong/PortLab/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/trungdoanhong/PortLab/releases/tag/v1.1.0
[1.0.0]: https://github.com/trungdoanhong/PortLab/releases/tag/v1.0.0
