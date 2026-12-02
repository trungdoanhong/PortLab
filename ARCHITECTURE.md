# PortLab architecture & team contract

PortLab is an open-source (MIT) serial + TCP/UDP terminal for macOS, Windows and
Linux. Tauri 2 (Rust) backend, React 19 + TypeScript frontend.

**Product principle: simple first screen, deep customization on demand.**
A first-time user picks a device and clicks Connect (baud auto-detected, friendly
device names, plain-language errors). Power features (panels, macros, scripts,
auto-responses, bridges, decoders, plugins) appear only when asked for — via
"+ Add panel", the Ctrl/Cmd+K palette, templates, workspace files and plugins.
Default UI language is English; Vietnamese is complete too (Settings → Language).

## Layout

```
crates/portlab-core/   Rust engine, no Tauri dependency. `cargo test -p portlab-core`
  src/types.rs         ★ shared data contract (mirrored in src/api/types.ts)
  src/error.rs, bus.rs ★ Error{code,message}, broadcast event bus
  src/engine.rs        ★ facade; every Tauri command calls one Engine method
  src/transport/       serial / tcp client / tcp server / udp drivers
  src/session/         SessionManager: lifecycle, framing, seq, log ring, stats, send, repeat
  src/pipeline/        framer, encoder (ascii/hex/escaped), checksums, matcher, stats
  src/store/           log ring buffer, file logger / export
  src/device/          port listing + friendly names, hot-plug watcher, baud auto-detect
  src/config/          settings, device profiles, workspace load/save/migrate, templates
  src/features/        auto-responder, bridges, JS scripts (QuickJS), decoders, plugins
src-tauri/             thin Tauri shell: commands.rs, event streaming, plugins, packaging
src/                   React UI
  api/                 ★ types.ts (mirror), commands.ts (invoke wrappers), index.ts, mock.ts
  store/               app.ts (zustand), ★ frames.ts, ★ events.ts, eventLoop.ts
  i18n/                ★ index.ts runtime; core.ts / panels.ts dictionaries
  styles/tokens.css    ★ design tokens (light/dark)
  screens/             Start (device picker), Session (tabs + PanelHost)
  components/          terminal/ (log view + send bar), palette/, common/ ...
  panels/              PanelHost (dockview) + panels: macro, stats, chart, decoder, ...
  workspace/           ★ store.ts, file open/save, templates gallery
templates/             built-in workspace templates (*.json, embedded in the binary)
tools/virtual-device/  `vdev`: virtual serial (PTY) and TCP/UDP fake devices for testing
docs/                  user guide, scripting API, plugin format, development, release
```
★ = contract files written by the lead. Do not change their existing public API;
additive changes are OK only where marked. If a contract is wrong or missing
something you need, keep going with the closest workable option and list it in
your final report under **Contract issues** — the lead resolves them at integration.

## Data flow

```
transport task ──raw bytes──▶ SessionManager ──Framer──▶ Frame{seq,ts,dir,data,peer}
                                   │  ├─▶ LogRing (per session, capacity = settings.maxLogFrames)
                                   │  ├─▶ FileLogger (optional)
                                   └──────▶ Bus (broadcast<Event>) ──▶ AutoResponder / Bridges / Scripts
                                                     └──▶ Tauri shell: batches ≤30 ms ─Channel<Event[]>─▶ UI eventLoop
UI eventLoop ──▶ frames.append() (non-reactive buffer) + zustand (state/stats/ports) + dispatchCoreEvents()
UI actions ──▶ api.* (invoke) ──▶ Engine ──▶ SessionManager / ConfigStore / features
```

- TX frames are emitted on the bus too (dir="tx"), with the same per-session seq counter.
- Bytes travel to the UI as base64 (`Frame.data`). Timestamps are µs since epoch.
- If the shell's bus receiver lags, it sends `{kind:"error", code:"other", message:"lagged:<n>"}`;
  the UI then re-syncs logs with `api.logQuery`.
- Errors: every command rejects with `{code, message}`. The UI shows a friendly,
  translated text keyed by `code` (e.g. portBusy → "Cổng đang được ứng dụng khác sử dụng…").

## Frontend contract

- Import the API only from `src/api` (index.ts picks Tauri or the in-browser mock).
- Colors/sizes only via CSS variables in `src/styles/tokens.css`. No hard-coded colors.
  Plain CSS files next to components (`Foo.css`) — no CSS framework. Icons: `@tabler/icons-react`.
- Text only via `useT()`/`t()` with keys in your own dictionary file (core.ts or panels.ts),
  both `vi` and `en` filled.
- `frames` (src/store/frames.ts): `get(session)`, `subscribe(session, cb)`, `onClear`.
- `onCoreEvent(kind, cb)` (src/store/events.ts) for scriptLog, ruleFired, repeatDone...
- `useApp` (src/store/app.ts): sessions, active session, ports, settings.
- `useWorkspace` (src/workspace/store.ts): macros, highlights, auto-responses, decoders, layout.
- `registerCommands([...])` (src/components/palette/registry.ts) to add palette commands.
- `<PanelHost sessionId>` (ui-panels) hosts `<TerminalPanel sessionId>` (ui-core) as its
  fixed center panel.

## Ownership (parallel agents — edit ONLY your own paths)

| Agent | Owns |
|---|---|
| session | `crates/portlab-core/src/{transport,session}/**`, `crates/portlab-core/tests/session_*.rs` |
| pipeline | `crates/portlab-core/src/{pipeline,store}/**`, `crates/portlab-core/tests/pipeline_*.rs` |
| device-config | `crates/portlab-core/src/{device,config}/**`, `templates/**`, `crates/portlab-core/tests/config_*.rs` |
| features | `crates/portlab-core/src/features/**`, `crates/portlab-core/tests/features_*.rs`, `docs/scripting.md`, `docs/plugins.md`, `examples/**` |
| shell | `src-tauri/**` |
| ui-core | `src/main.tsx`, `src/App.tsx`, `src/App.css`, `src/styles/**` (tokens.css additive only), `src/store/{app,eventLoop}.ts` + new files there, `src/i18n/core.ts`, `src/screens/**`, `src/components/{terminal,log,send,common}/**`, `src/lib/**`, `src/api/mock.ts` |
| ui-panels | `src/panels/**`, `src/components/palette/**` (registry.ts API additive only), `src/workspace/**` (store.ts additive only), `src/components/settings/**`, `src/i18n/panels.ts` |
| release | `.github/**`, `README.md`, `README.vi.md`, `LICENSE`, `CONTRIBUTING.md`, `CHANGELOG.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `docs/{user-guide,development,release}*.md`, `tools/virtual-device/**`, `scripts/**`, `.vscode/**` |
| lead | everything ★, root `Cargo.toml`, `package.json`, `crates/portlab-core/Cargo.toml`, integration |

### Rules for parallel work
- Build with your own target dir to avoid lock contention:
  `CARGO_TARGET_DIR=target/<agent> cargo test -p portlab-core`.
- Don't run `npm install` / change `package.json`. Don't edit Cargo manifests you
  don't own. If you truly need a new dependency, the owner of the manifest is the lead:
  name it in your report (crate/package, version, why) and work around it meanwhile.
- Other agents' modules may still be `todo!()` stubs when you start. Code against the
  signatures; test your own logic in isolation first; re-run integration tests later.
- Never commit, push, or touch git state. Never delete files you don't own.
- `cargo fmt` your files; no `clippy` warnings in your files; `npx tsc -b --noEmit` clean for TS.
- Finish with a short report: what's done, tests run + results, known gaps, contract issues.
