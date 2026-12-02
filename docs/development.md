# Developing PortLab

This page gets you from a fresh clone to a running development build, explains
the tests, and shows how to exercise PortLab without hardware using `vdev`.

## Architecture in one minute

PortLab is a [Tauri 2](https://tauri.app) app:

```
crates/portlab-core/   Rust engine (no Tauri dependency): transports, sessions,
                       framing, logging, device detection, config, features
src-tauri/             thin Tauri shell: commands → Engine, event streaming, packaging
src/                   React 19 + TypeScript UI (Vite)
templates/             built-in workspace templates (embedded in the binary)
tools/virtual-device/  `vdev`: fake serial/TCP/UDP devices for testing
```

Data flows from a transport task → `SessionManager` (framing, log ring, stats) →
an event bus → the shell, which batches events every ≤30 ms over a Tauri channel
to the UI. UI actions call `api.*` → Tauri command → one `Engine` method.
`crates/portlab-core/src/types.rs` is the data contract, mirrored 1:1 in
`src/api/types.ts`.

Read **[ARCHITECTURE.md](../ARCHITECTURE.md)** for the full picture, the
frontend contract and module ownership.

## Prerequisites

| | Version |
|---|---|
| Node.js | 22 or newer (`node --version`) |
| Rust | latest stable via [rustup](https://rustup.rs) (`rustup component add rustfmt clippy`) |

Plus the platform toolchain and libraries Tauri needs:

**macOS**

```bash
xcode-select --install
```

**Windows**

- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the
  *Desktop development with C++* workload.
- WebView2 runtime — preinstalled on Windows 10 (1803+) and 11.

**Linux — Debian / Ubuntu (22.04+)**

```bash
sudo apt update
sudo apt install -y build-essential pkg-config file libssl-dev libxdo-dev \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libudev-dev
```

**Linux — Fedora**

```bash
sudo dnf install -y webkit2gtk4.1-devel openssl-devel libappindicator-gtk3-devel \
  librsvg2-devel libxdo-devel systemd-devel patchelf
sudo dnf group install -y "c-development"
```

**Linux — Arch**

```bash
sudo pacman -S --needed base-devel webkit2gtk-4.1 openssl libappindicator-gtk3 \
  librsvg xdotool systemd-libs patchelf
```

On Linux also add yourself to the `dialout` group (Arch: `uucp`) to open real serial ports.

## Run it

```bash
npm install
npm run tauri dev
```

`tauri dev` starts Vite on `http://localhost:1420` and launches the desktop app
with hot reload for the UI; Rust changes trigger a rebuild and restart.

UI-only work: `npm run dev` and open `http://localhost:1420` in a browser. Outside
Tauri, `src/api/index.ts` switches to the in-browser mock (`src/api/mock.ts`), so
screens work without the Rust backend.

Useful environment variables:

| Variable | Effect |
|---|---|
| `RUST_LOG=debug` (or `portlab_core=trace`) | More backend logging (stderr + log file) |
| `PORTLAB_NO_UPDATE_CHECK=1` | Skip the update check on start |

## Tests and checks

CI ([.github/workflows/ci.yml](../.github/workflows/ci.yml)) runs these on macOS,
Windows and Linux. Run them before opening a pull request:

```bash
npm run typecheck                         # tsc -b --noEmit
npm test                                  # vitest (src/**/*.test.ts(x))
npm run build                             # frontend bundle (needed before cargo builds src-tauri)
cargo fmt --all --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
```

Narrower loops:

```bash
cargo test -p portlab-core                     # engine only, no WebView needed
cargo test -p portlab-core --test <file>       # one file from crates/portlab-core/tests/
cargo test -p portlab-virtual-device           # vdev responders (AT, Modbus, NMEA…)
npx vitest src/components/terminal             # one frontend folder, watch mode
```

End-to-end check through a real OS serial port (macOS / Linux), using the same
`Engine` API the app calls — AT exchange, a JS script, log query and CSV export:

```bash
cargo run -p portlab-virtual-device --release -- pty --mode at     # prints "PORT /dev/ttys00N"
VDEV_PORT=/dev/ttys00N cargo test -p portlab-core --test e2e_vdev -- --ignored --nocapture
```

When several people (or agents) build in parallel, give each a separate target
directory to avoid lock contention: `CARGO_TARGET_DIR=target/<name> cargo test …`.

Release-like local build:

```bash
npm run tauri build                         # installers in target/release/bundle/
npx tauri build --debug --no-bundle         # quick compile check of the whole app
```

## Virtual devices (`vdev`)

`tools/virtual-device` builds the `vdev` binary: fake devices for manual testing
and demos. Run it with `cargo run -p portlab-virtual-device -- <command>` (or
build once and use `target/debug/vdev`).

### Commands

```bash
vdev pty        --mode <mode> [--rate N] [--link PATH]     # virtual serial port (macOS/Linux)
vdev tcp-server --port P [--bind 127.0.0.1] --mode <mode>  # use a PortLab "TCP client" session
vdev tcp-client --host H --port P --mode <mode>            # use a PortLab "TCP server" session
vdev udp        --port P [--bind 127.0.0.1] [--remote H:P] --mode <mode>
```

Add `-v` to print every received/sent chunk as hex. Stop with Ctrl+C.

### Modes

| Mode | Behaviour |
|---|---|
| `echo` | Sends every byte back |
| `at` | AT modem: `AT`→`OK`, `ATI` (model info), `AT+GMR` (version), `AT+CSQ` (signal, drifts 19–27), `ATE0/ATE1` (echo), `AT+CGMI/CGMM/CGSN`, `ATZ`; anything else → `ERROR`. Commands end with CR; replies use `\r\n…\r\n\r\nOK\r\n` framing |
| `modbus` | Modbus RTU slave, id 1. FC 03/04/06/16, CRC-16/MODBUS. Holding register *n* = *n* (0–99); input registers 0–2 = 253 (25.3 °C), 655 (65.5 %RH), 1013 (hPa), others 1000+*n*. Exceptions: 01 unknown function, 02 address outside 0–99, 03 bad quantity. Other slave ids are ignored; broadcast (id 0) writes are applied silently |
| `modbus-tcp` | Same register map over Modbus TCP (MBAP header, unit id 1/0/255). Network modes only |
| `nmea` | GPS: `$GPGGA` + `$GPRMC` once per second with valid checksums, moving slowly NE from Ho Chi Minh City |
| `stream` | `00000001 PORTLAB-STREAM ABC…Z\r\n` lines (52 bytes each) at exactly `--rate` bytes/s (default 1000), for throughput and log-performance tests |

### Virtual serial port (macOS / Linux)

```bash
$ cargo run -p portlab-virtual-device -- pty --mode modbus
vdev: Modbus device ready
PORT /dev/ttys012
```

Open the printed path in PortLab (type it into the port field if it is not
listed — Linux `/dev/pts/*` ports are usually not enumerated). Any baud rate
works; a PTY ignores it. `--link /tmp/ttyVDEV0` creates a stable symlink so
saved workspaces keep working across runs.

Then, for example, send `01 03 00 00 00 0A` with CRC-16/MODBUS and attach the
Modbus RTU decoder, or load the *Modbus RTU* template.

### Windows

PTYs do not exist on Windows; `vdev pty` prints instructions instead. Use
[com0com](https://sourceforge.net/projects/com0com/) to create a virtual
null-modem pair (e.g. `COM20 ⇄ COM21`, tick *use Ports class*), open one end in
PortLab and the other in a second PortLab tab or another tool. The network modes
of `vdev` work everywhere:

```powershell
cargo run -p portlab-virtual-device -- tcp-server --port 5020 --mode modbus-tcp
```

### Recipes

| Goal | Run | In PortLab |
|---|---|---|
| AT macros / template | `vdev pty --mode at` | Serial → printed path, template *AT modem* |
| Modbus decoder | `vdev pty --mode modbus` | Serial, decoder *Modbus RTU*, send FC03 with CRC |
| Modbus TCP | `vdev tcp-server --port 5020 --mode modbus-tcp` | TCP client `127.0.0.1:5020`, decoder *Modbus TCP* |
| NMEA + chart | `vdev pty --mode nmea` | Serial, decoder *NMEA*, Chart panel |
| Throughput / long logs | `vdev tcp-server --port 7000 --mode stream --rate 200000` | TCP client, Statistics panel |
| TCP server sessions | start a PortLab TCP server on 5000, then `vdev tcp-client --port 5000 --mode at` | — |
| UDP | `vdev udp --port 9000 --mode echo` | UDP, remote `127.0.0.1:9000` |
| Bridge | `vdev pty --mode at` + PortLab TCP server 5000 + bridge | `nc 127.0.0.1 5000`, type `AT` |

## Coding rules (summary)

The full rules are in [ARCHITECTURE.md](../ARCHITECTURE.md). The essentials:

- **Rust**: `cargo fmt`, no clippy warnings, errors as `Error { code, message }`
  with a meaningful `ErrorCode`; the core crate never depends on Tauri.
- **TypeScript**: strict types; import the API only from `src/api`; keep
  `src/api/types.ts` in sync with `types.rs`.
- **UI text** only through `t()`/`useT()` — always fill **both `vi` and `en`**.
  English is the default language.
- **Styling**: colours and sizes only via CSS variables from
  `src/styles/tokens.css` (light + dark); plain CSS files next to components;
  icons from `@tabler/icons-react`.
- **Product principle**: keep the first screen simple; new power features go
  into panels, the Ctrl/Cmd+K palette, templates or plugins.
- Errors shown to users must be plain language with a hint on how to fix them.
- Add tests with behaviour changes and a `CHANGELOG.md` line for user-visible ones.

## Related docs

- [Scripting API](scripting.md) · [Plugin format](plugins.md)
- [Releasing](release.md)
- [Contributing](../CONTRIBUTING.md)
