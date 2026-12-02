// OWNER: ui-core. In-browser fake backend implementing the full Api so the UI can be
// developed and screenshotted with `npm run dev` (no Tauri, no hardware).
//
// Devices:
//   COM3  "ESP32 (CP2102)"     115200 — ESP-IDF style coloured boot log + sensor lines, AT firmware
//   COM5  "USB Serial (CH340)" 9600   — silent AT modem (baud detection finds nothing)
//   COM7  "Arduino Uno"        9600   — plugs in ~6 s after start, prints a counter
// Network: TCP client = echo server (port 1 → refused, host "10.255.255.1" → timeout,
// "*.invalid" → unreachable); TCP server gets two fake clients; UDP echoes + a beacon peer.
// AI control (MCP): when enabled, a fake AI client connects after ~3 s, opens COM3, sends
// AT+GMR and reads the log; activity is delivered through `mockOnMcpActivity`.
// Monitor: serial proxy = a program polling the device (Modbus RTU, or AT commands when the
// device is COM3), virtual port /tmp/portlab-<port>, one "line settings" notice; tap = the
// same two-sided traffic, read-only. OS = macOS unless localStorage "portlab.mock.os" is
// "windows" / "linux" (Windows adds com0com ports COM9 ⇄ CNCB0).
// Port sharing: COM → network as TCP server = two fake clients (192.168.1.20 / .31, or
// 127.0.0.1 when bound to localhost) query the device; as TCP client = the remote polls it.
// Network → virtual COM: virtual port /tmp/portlab-net-<host>-<port>; the "Program" asks a
// fake meter behind a device server. RFC 2217 adds line-change notices. Startup sessions are
// kept in localStorage and enabled ones open when the mock starts.
import type { Api } from "./commands";
import type * as T from "./types";
import { bytesToB64, b64ToBytes } from "./types";
import { crc16Modbus, encodePayload } from "../lib/checksum";
import {
  defaultVirtualPath,
  monitorSides,
  transportPorts,
} from "../lib/monitor";
import {
  BIND_ALL,
  defaultNetVirtualPath,
  shareLocalName,
  shareNetLabel,
} from "../lib/share";
import { bytesToText, concatBytes, textBytes } from "../lib/bytes";
import { makeMatcher } from "../lib/highlight";

// ── helpers ──

const nowUs = () => Date.now() * 1000;
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const fail = (code: T.ErrorCode, message: string): T.CoreError => ({
  code,
  message,
});

const DEFAULT_SETTINGS: T.AppSettings = {
  theme: "system",
  language: "en",
  maxLogFrames: 100_000,
  defaultFraming: {
    mode: "delimiter",
    delimiter: [0x0a],
    include: true,
    timeoutMs: 50,
  },
  defaultView: {
    mode: "text",
    timestamps: "absolute",
    ansiColors: true,
    showTx: true,
  },
  checkUpdates: true,
  fontSize: 13,
  lastWorkspace: null,
  mcpEnabled: false,
  mcpPort: 47820,
};

function loadLocal<V>(key: string, fallback: V): V {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}
function saveLocal(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* storage unavailable */
  }
}

// ── event queue (batched like the Tauri shell, ~30 ms) ──

let subscriber: ((events: T.CoreEvent[]) => void) | null = null;
let queue: T.CoreEvent[] = [];
let flushTimer: ReturnType<typeof setInterval> | null = null;

function emit(e: T.CoreEvent) {
  queue.push(e);
}
function flush() {
  if (!subscriber || queue.length === 0) return;
  const batch = queue;
  queue = [];
  subscriber(batch);
}

// ── ports ──

const PORTS: T.PortInfo[] = [
  {
    name: "COM3",
    kind: "usb",
    vid: 0x10c4,
    pid: 0xea60,
    serialNumber: "0001",
    manufacturer: "Silicon Labs",
    product: "CP2102 USB to UART Bridge Controller",
    friendlyName: "ESP32 (CP2102)",
    chip: "CP210x",
  },
  {
    name: "COM5",
    kind: "usb",
    vid: 0x1a86,
    pid: 0x7523,
    serialNumber: null,
    manufacturer: "QinHeng Electronics",
    product: "USB Serial",
    friendlyName: "USB Serial (CH340)",
    chip: "CH340",
  },
];
const LATE_PORT: T.PortInfo = {
  name: "COM7",
  kind: "usb",
  vid: 0x2341,
  pid: 0x0043,
  serialNumber: "85736313",
  manufacturer: "Arduino",
  product: "Arduino Uno",
  friendlyName: "Arduino Uno",
  chip: "ATmega16U2",
};
const MOCK_OS: string = (() => {
  try {
    return localStorage.getItem("portlab.mock.os") || "macos";
  } catch {
    return "macos";
  }
})();
const IS_WIN = MOCK_OS === "windows";
/** USB-RS485 adapter wired to a Modbus energy meter (silent unless polled). */
const METER_PORT = IS_WIN ? "COM4" : "/dev/cu.usbserial-0001";
PORTS.push({
  name: METER_PORT,
  kind: "usb",
  vid: 0x0403,
  pid: 0x6001,
  serialNumber: "A10KZ3PQ",
  manufacturer: "FTDI",
  product: "FT232R USB UART",
  friendlyName: "USB-RS485 (FT232R)",
  chip: "FTDI",
});
if (IS_WIN) {
  // com0com pair: the program opens COM9 (renamed CNCA0), PortLab opens CNCB0.
  for (const name of ["COM9", "CNCB0"])
    PORTS.push({
      name,
      kind: "virtual",
      vid: null,
      pid: null,
      serialNumber: null,
      manufacturer: "Vyacheslav Frolov",
      product: "com0com - serial port emulator",
      friendlyName: `com0com - serial port emulator (${name})`,
      chip: "com0com",
    });
}
const NATIVE_BAUD: Record<string, number> = {
  COM3: 115200,
  COM5: 9600,
  COM7: 9600,
};
let ports = [...PORTS];

// ── workspace files written by the app (persisted per browser) ──
const MOCK_FILES_KEY = "portlab.mock.files";
function mockFiles(): Record<string, T.Workspace> {
  try {
    return JSON.parse(localStorage.getItem(MOCK_FILES_KEY) ?? "{}") as Record<
      string,
      T.Workspace
    >;
  } catch {
    return {};
  }
}

// ── device names (persisted per browser) ──
const ALIAS_KEY = "portlab.mock.aliases";
type MockAlias = { name: string; note: string | null };
function loadAliases(): Record<string, MockAlias> {
  try {
    return JSON.parse(localStorage.getItem(ALIAS_KEY) ?? "{}") as Record<
      string,
      MockAlias
    >;
  } catch {
    return {};
  }
}
function saveAliases(a: Record<string, MockAlias>) {
  try {
    localStorage.setItem(ALIAS_KEY, JSON.stringify(a));
  } catch {
    /* storage unavailable */
  }
}
function withAlias(p: T.PortInfo): T.PortInfo {
  const a = loadAliases()[p.name];
  return { ...p, alias: a?.name ?? null, aliasNote: a?.note ?? null };
}
let lateTimerStarted = false;

function startHotplug() {
  if (lateTimerStarted) return;
  lateTimerStarted = true;
  setTimeout(() => {
    if (!ports.some((p) => p.name === LATE_PORT.name)) {
      ports = [...ports, LATE_PORT];
      emit({ kind: "portAdded", port: LATE_PORT });
    }
  }, 6000);
}

// ── sessions ──

interface MockSession {
  info: T.SessionInfo;
  seq: number;
  log: T.Frame[];
  timers: ReturnType<typeof setTimeout>[];
  intervals: ReturnType<typeof setInterval>[];
  rxPending: Map<
    string,
    { bytes: Uint8Array; timer: ReturnType<typeof setTimeout> | null }
  >;
  fileLog: string | null;
  dtr: boolean;
  rts: boolean;
  lastTx: number;
  lastRx: number;
}

let nextId = 1;
let nextJob = 1;
const sessions = new Map<T.SessionId, MockSession>();
const repeats = new Map<T.JobId, ReturnType<typeof setInterval>>();
let autoResponses: T.AutoResponseRule[] = [];
const bridges = new Map<T.JobId, T.BridgeInfo>();
const profiles = new Map<string, T.DeviceProfile>(
  Object.entries(
    loadLocal<Record<string, T.DeviceProfile>>("portlab.mock.profiles", {}),
  ),
);
let settings: T.AppSettings = loadLocal(
  "portlab.mock.settings",
  DEFAULT_SETTINGS,
);

const zeroStats = (): T.Stats => ({
  txBytes: 0,
  rxBytes: 0,
  txFrames: 0,
  rxFrames: 0,
  errors: 0,
  txRate: 0,
  rxRate: 0,
});

function capacity() {
  return Math.max(1000, settings.maxLogFrames);
}

function pushFrame(
  s: MockSession,
  dir: T.Direction,
  bytes: Uint8Array,
  peer?: string,
) {
  if (bytes.length === 0) return;
  const f: T.Frame = {
    session: s.info.id,
    seq: ++s.seq,
    ts: nowUs(),
    dir,
    data: bytesToB64(bytes),
  };
  if (peer) f.peer = peer;
  s.log.push(f);
  if (s.log.length > capacity()) s.log.splice(0, s.log.length - capacity());
  const st = s.info.stats;
  if (dir === "tx") {
    st.txBytes += bytes.length;
    st.txFrames++;
  } else {
    st.rxBytes += bytes.length;
    st.rxFrames++;
  }
  emit({ kind: "frame", ...f });
  if (dir === "rx") onRx(s, bytes);
}

/** Feed device output through the session's framing. */
function deviceOut(s: MockSession, bytes: Uint8Array, peer?: string) {
  if (s.info.state !== "connected") return;
  const framing = s.info.config.framing ?? settings.defaultFraming;
  const key = peer ?? "";
  if (framing.mode === "none" || framing.mode === "timeout") {
    pushFrame(s, "rx", bytes, peer);
    return;
  }
  const pend = s.rxPending.get(key) ?? {
    bytes: new Uint8Array(0),
    timer: null,
  };
  if (pend.timer) clearTimeout(pend.timer);
  let buf = concatBytes(pend.bytes, bytes);
  if (framing.mode === "length") {
    const n = Math.max(1, framing.len);
    while (buf.length >= n) {
      pushFrame(s, "rx", buf.slice(0, n), peer);
      buf = buf.slice(n);
    }
  } else {
    const d = framing.delimiter.length ? framing.delimiter : [0x0a];
    for (;;) {
      let at = -1;
      for (let i = 0; i + d.length <= buf.length && at < 0; i++) {
        let ok = true;
        for (let k = 0; k < d.length; k++) if (buf[i + k] !== d[k]) ok = false;
        if (ok) at = i;
      }
      if (at < 0) break;
      pushFrame(
        s,
        "rx",
        buf.slice(0, framing.include === false ? at : at + d.length),
        peer,
      );
      buf = buf.slice(at + d.length);
    }
  }
  const timeoutMs =
    (framing.mode === "delimiter" || framing.mode === "length"
      ? framing.timeoutMs
      : null) ?? 100;
  const entry = {
    bytes: buf,
    timer: null as ReturnType<typeof setTimeout> | null,
  };
  if (buf.length) {
    entry.timer = setTimeout(() => {
      const p = s.rxPending.get(key);
      if (p && p.bytes.length) {
        s.rxPending.set(key, { bytes: new Uint8Array(0), timer: null });
        pushFrame(s, "rx", p.bytes, peer);
      }
    }, timeoutMs);
  }
  s.rxPending.set(key, entry);
}

function later(s: MockSession, ms: number, fn: () => void) {
  const t = setTimeout(() => {
    s.timers = s.timers.filter((x) => x !== t);
    if (sessions.has(s.info.id)) fn();
  }, ms);
  s.timers.push(t);
}

function every(s: MockSession, ms: number, fn: () => void) {
  s.intervals.push(
    setInterval(
      () => sessions.has(s.info.id) && s.info.state === "connected" && fn(),
      ms,
    ),
  );
}

function setState(s: MockSession, state: T.SessionState, message?: string) {
  s.info.state = state;
  emit({ kind: "state", session: s.info.id, state, message: message ?? null });
}

function garbage(n: number): Uint8Array {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) out[i] = 0x80 + Math.floor(Math.random() * 0x7f);
  return out;
}

const C = {
  reset: "\x1b[0m",
  green: "\x1b[0;32m",
  yellow: "\x1b[0;33m",
  red: "\x1b[0;31m",
  cyan: "\x1b[0;36m",
};

function espBoot(s: MockSession) {
  const lines = [
    "ets Jun  8 2016 00:22:57\r\n",
    "rst:0x1 (POWERON_RESET),boot:0x13 (SPI_FAST_FLASH_BOOT)\r\n",
    `${C.green}I (29) boot: ESP-IDF v5.1.2 2nd stage bootloader${C.reset}\r\n`,
    `${C.green}I (312) cpu_start: Starting scheduler on PRO CPU.${C.reset}\r\n`,
    `${C.green}I (482) wifi: connected to PortLab-AP, rssi -48${C.reset}\r\n`,
    `${C.yellow}W (533) mqtt: broker not configured, using defaults${C.reset}\r\n`,
    "ready\r\n",
  ];
  lines.forEach((l, i) =>
    later(s, 120 + i * 60, () => deviceOut(s, textBytes(l))),
  );
}

// ── monitor (serial proxy / tap) ──

function withCrc(bytes: number[]): Uint8Array {
  const b = Uint8Array.from(bytes);
  const crc = crc16Modbus(b);
  return Uint8Array.from([...bytes, crc & 0xff, crc >> 8]);
}

/** Modbus RTU slave answer to a request, or null (no answer). */
function modbusReply(req: Uint8Array, regs: () => number[]): Uint8Array | null {
  if (
    req.length < 8 ||
    crc16Modbus(req.slice(0, req.length - 2)) !==
      (req[req.length - 2] | (req[req.length - 1] << 8))
  )
    return null; // bad CRC: a real slave stays silent
  const [addr, fn] = req;
  if (fn === 0x03 || fn === 0x04) {
    const n = Math.min(16, (req[4] << 8) | req[5]);
    const values = regs().slice(0, n);
    while (values.length < n) values.push(Math.floor(Math.random() * 1000));
    return withCrc([
      addr,
      fn,
      n * 2,
      ...values.flatMap((v) => [(v >> 8) & 0xff, v & 0xff]),
    ]);
  }
  if (fn === 0x06) return Uint8Array.from(req.slice(0, 8));
  return withCrc([addr, fn | 0x80, 0x01]);
}

function isModbusLike(bytes: Uint8Array): boolean {
  return (
    bytes.length >= 4 && bytes[0] >= 1 && bytes[0] <= 247 && !isText(bytes)
  );
}

/** Two-sided conversation: side 0 (program / A) asks, side 1 (device / B) answers. */
function startConversation(s: MockSession, devicePort: string) {
  const [ask, answer] = s.info.peers;
  if (devicePort === "COM3") {
    const script: [string, string][] = [
      ["AT\r\n", "\r\nOK\r\n"],
      ["AT+CSQ\r\n", "+CSQ: 23,99\r\n\r\nOK\r\n"],
      ["AT+CREG?\r\n", "+CREG: 0,1\r\n\r\nOK\r\n"],
      [
        "AT+CWJAP?\r\n",
        '+CWJAP:"PortLab-AP","aa:bb:cc:dd:ee:ff",6,-48\r\n\r\nOK\r\n',
      ],
      ["AT+CIPSEND=5\r\n", "\r\nOK\r\n> "],
    ];
    let i = 0;
    every(s, 1600, () => {
      const [q, a] = script[i++ % script.length];
      deviceOut(s, textBytes(q), ask);
      later(s, 12 + Math.random() * 25, () =>
        deviceOut(s, textBytes(a), answer),
      );
    });
    return;
  }
  let cycle = 0;
  const regs = () => [
    2290 + Math.round(Math.random() * 30),
    517 + Math.round(Math.random() * 40),
  ];
  const poll = () => {
    cycle++;
    const write = cycle % 6 === 0;
    const req = write
      ? withCrc([0x01, 0x06, 0x00, 0x10, 0x00, 0x64])
      : withCrc([0x01, 0x03, 0x00, 0x00, 0x00, 0x02]);
    deviceOut(s, req, ask);
    if (cycle % 11 === 0) {
      // The meter misses a poll now and then: the program retries after its timeout.
      later(s, 320, () => {
        deviceOut(s, req, ask);
        later(s, 15 + Math.random() * 15, () =>
          deviceOut(s, modbusReply(req, regs)!, answer),
        );
      });
      return;
    }
    later(s, 14 + Math.random() * 18, () =>
      deviceOut(s, modbusReply(req, regs)!, answer),
    );
  };
  every(s, 1000, poll);
  later(s, 250, poll);
}

function startMonitor(s: MockSession) {
  const cfg = s.info.config.transport;
  if (cfg.type === "serialProxy") {
    startConversation(s, cfg.device.port);
    if (cfg.mirror !== false)
      later(s, 1200, () => {
        const d = cfg.device;
        const fmt = `${d.dataBits ?? 8}${(d.parity ?? "none") === "none" ? "N" : d.parity === "odd" ? "O" : "E"}${d.stopBits ?? 1}`;
        emit({
          kind: "notice",
          session: s.info.id,
          message: `${s.info.peers[0]} set ${d.baud} ${fmt} — applied to ${portLabel(d.port)}`,
        });
      });
  } else if (cfg.type === "serialTap") {
    startConversation(s, cfg.a.port);
  }
}

function portLabel(p: string): string {
  return p.split("/").pop() ?? p;
}

function startDevice(s: MockSession) {
  const cfg = s.info.config.transport;
  if (cfg.type === "serialProxy" || cfg.type === "serialTap") {
    startMonitor(s);
    return;
  }
  if (cfg.type === "serialShare" || cfg.type === "virtualShare") {
    startShare(s);
    return;
  }
  if (cfg.type === "serial") {
    const wrongBaud =
      NATIVE_BAUD[cfg.port] && NATIVE_BAUD[cfg.port] !== cfg.baud;
    emit({
      kind: "signals",
      session: s.info.id,
      signals: { cts: s.rts, dsr: s.dtr, cd: false, ri: false },
    });
    if (cfg.port === "COM3") {
      if (wrongBaud)
        every(s, 1500, () =>
          deviceOut(s, garbage(12 + Math.floor(Math.random() * 20))),
        );
      else {
        espBoot(s);
        let t = 1000;
        every(s, 2000, () => {
          t += 2000;
          const temp = (24 + Math.random() * 3).toFixed(1);
          const hum = Math.round(38 + Math.random() * 6);
          const roll = Math.random();
          const line =
            roll < 0.08
              ? `${C.red}E (${t}) sensor: read error, retrying${C.reset}\r\n`
              : `${C.cyan}I (${t}) sensor: temp=${temp} hum=${hum}${C.reset}\r\n`;
          deviceOut(s, textBytes(line));
        });
      }
    } else if (cfg.port === "COM7") {
      let n = 0;
      if (wrongBaud) every(s, 1000, () => deviceOut(s, garbage(10)));
      else
        every(s, 1000, () =>
          deviceOut(
            s,
            textBytes(
              `Hello from Arduino! count=${++n} millis=${n * 1000}\r\n`,
            ),
          ),
        );
    }
  } else if (cfg.type === "tcpServer") {
    const peers = ["192.168.1.23:51234", "192.168.1.40:49822"];
    peers.forEach((peer, i) =>
      later(s, 800 + i * 1700, () => {
        s.info.peers = [...s.info.peers, peer];
        emit({ kind: "peerConnected", session: s.info.id, peer });
        later(s, 200, () =>
          deviceOut(s, textBytes(`hello from ${peer.split(":")[0]}\n`), peer),
        );
      }),
    );
    every(s, 5000, () => {
      for (const p of s.info.peers)
        deviceOut(
          s,
          textBytes(`ping ${Math.round(Math.random() * 1000)}\n`),
          p,
        );
    });
  } else if (cfg.type === "udp") {
    const beacon = "192.168.1.77:4210";
    every(s, 3000, () => {
      if (!s.info.peers.includes(beacon)) {
        s.info.peers = [...s.info.peers, beacon];
        emit({ kind: "peerConnected", session: s.info.id, peer: beacon });
      }
      deviceOut(
        s,
        textBytes(`beacon id=7 rssi=${-55 - Math.round(Math.random() * 10)}\n`),
        beacon,
      );
    });
  }
}

function atReply(line: string): string | null {
  const cmd = line.trim().toUpperCase();
  if (!cmd) return null;
  if (cmd === "AT") return "\r\nOK\r\n";
  if (cmd === "AT+GMR")
    return "AT version:2.4.0.0(4c6eb5e - ESP32 - May 20 2022)\r\nSDK version:v4.4.4\r\ncompile time:Jun  1 2022\r\n\r\nOK\r\n";
  if (cmd === "ATI") return "PortLab virtual modem v1.0\r\n\r\nOK\r\n";
  if (cmd === "AT+RST") return "\r\nOK\r\n";
  if (cmd.startsWith("AT+CWJAP?"))
    return '+CWJAP:"PortLab-AP","aa:bb:cc:dd:ee:ff",6,-48\r\n\r\nOK\r\n';
  return "\r\nERROR\r\n";
}

function isText(bytes: Uint8Array): boolean {
  for (const b of bytes)
    if (b < 0x09 || (b > 0x0d && b < 0x20) || b === 0x7f) return false;
  return true;
}

/** Device reaction to bytes we sent. */
function deviceIn(s: MockSession, bytes: Uint8Array, target?: T.Target) {
  const cfg = s.info.config.transport;
  const delay = 25 + Math.random() * 40;
  if (cfg.type === "serialShare" || cfg.type === "virtualShare") {
    shareIn(s, bytes, target);
    return;
  }
  if (cfg.type === "serialProxy") {
    // Bytes injected towards the device get the device's answer (seen as coming from it);
    // the program side does not react in the mock.
    const [, device] = s.info.peers;
    if (target?.kind === "peer" && target.addr !== device) return;
    if (isModbusLike(bytes)) {
      const reply = modbusReply(bytes, () => [2300, 520]);
      if (reply)
        later(s, 15 + Math.random() * 15, () => deviceOut(s, reply, device));
    } else if (isText(bytes)) {
      for (const line of new TextDecoder().decode(bytes).split(/\r\n|\r|\n/)) {
        const reply = atReply(line);
        if (reply !== null)
          later(s, delay, () => deviceOut(s, textBytes(reply), device));
      }
    }
    return;
  }
  if (cfg.type === "serial") {
    const wrongBaud =
      NATIVE_BAUD[cfg.port] && NATIVE_BAUD[cfg.port] !== cfg.baud;
    if (wrongBaud) {
      later(s, delay, () => deviceOut(s, garbage(bytes.length + 3)));
      return;
    }
    if (!isText(bytes)) {
      later(s, delay, () => deviceOut(s, bytes));
      return;
    }
    const text = new TextDecoder().decode(bytes);
    for (const line of text.split(/\r\n|\r|\n/)) {
      const reply = atReply(line);
      if (reply === null) continue;
      later(s, delay, () => {
        deviceOut(s, textBytes(reply));
        if (line.trim().toUpperCase() === "AT+RST" && cfg.port === "COM3")
          later(s, 300, () => espBoot(s));
      });
    }
  } else if (cfg.type === "tcpClient") {
    later(s, delay, () => deviceOut(s, bytes));
  } else if (cfg.type === "tcpServer") {
    const peers = target?.kind === "peer" ? [target.addr] : s.info.peers;
    for (const p of peers)
      later(s, delay, () =>
        deviceOut(s, concatBytes(textBytes("ack: "), bytes), p),
      );
  } else if (cfg.type === "udp") {
    const remote =
      target?.kind === "peer"
        ? target.addr
        : cfg.remoteHost && cfg.remotePort
          ? `${cfg.remoteHost}:${cfg.remotePort}`
          : null;
    if (remote) later(s, delay, () => deviceOut(s, bytes, remote));
  }
}

function onRx(s: MockSession, bytes: Uint8Array) {
  // auto-responses (text rules only in the mock)
  const text = bytesToText(bytes);
  for (const r of autoResponses) {
    if (r.enabled === false || (r.session != null && r.session !== s.info.id))
      continue;
    const m = makeMatcher(r.pattern, r.kind ?? "text");
    if (!m || !m(text, bytes)) continue;
    emit({ kind: "ruleFired", ruleId: r.id, session: s.info.id });
    later(
      s,
      r.delayMs ?? 0,
      () =>
        void doSend({ session: s.info.id, payload: r.response }).catch(
          () => {},
        ),
    );
  }
  // bridges
  for (const b of bridges.values()) {
    const { a, b: bb, bidirectional } = b.config;
    let to: MockSession | undefined;
    if (a === s.info.id) {
      to = sessions.get(bb);
      b.bytesAToB += bytes.length;
    } else if (bb === s.info.id && bidirectional !== false) {
      to = sessions.get(a);
      b.bytesBToA += bytes.length;
    }
    if (to && to.info.state === "connected") pushFrame(to, "tx", bytes);
  }
}

/** Hand-typed virtual/PTY paths (e.g. from `vdev pty`) behave like a silent AT modem. */
function isVirtualPath(p: string): boolean {
  return /^\/dev\//.test(p);
}

function getSession(id: T.SessionId): MockSession {
  const s = sessions.get(id);
  if (!s) throw fail("notFound", `session ${id} not found`);
  return s;
}

async function doSend(req: T.SendRequest): Promise<number> {
  const s = getSession(req.session);
  if (s.info.state !== "connected")
    throw fail("disconnected", "session is not connected");
  const tr = s.info.config.transport;
  if (tr.type === "serialTap")
    throw fail("invalidConfig", "a hardware tap is read-only: it cannot send");
  const enc = encodePayload(req.payload);
  if (!enc.ok)
    throw fail("invalidInput", `invalid ${req.payload.format ?? "ascii"} data`);
  let peer = req.target?.kind === "peer" ? req.target.addr : undefined;
  if (tr.type === "serialProxy") {
    const sides = s.info.peers;
    if (peer != null && !sides.includes(peer))
      throw fail(
        "invalidInput",
        `unknown side "${peer}" (use ${sides.join(" or ")})`,
      );
    peer ??= sides[1]; // Target::All = the device side
  } else if (tr.type === "serialShare" || tr.type === "virtualShare") {
    if (peer != null && !s.info.peers.includes(peer))
      throw fail("invalidInput", `"${peer}" is not connected`);
    // Target::All = every network peer: the TX frame carries no peer.
  }
  pushFrame(s, "tx", enc.bytes, peer);
  deviceIn(s, enc.bytes, req.target);
  return enc.bytes.length;
}

function defaultName(cfg: T.TransportConfig): string {
  switch (cfg.type) {
    case "serial":
      return ports.find((p) => p.name === cfg.port)?.friendlyName ?? cfg.port;
    case "tcpClient":
      return `${cfg.host}:${cfg.port}`;
    case "tcpServer":
      return `Server :${cfg.port}`;
    case "udp":
      return `UDP :${cfg.localPort}`;
    case "serialProxy":
    case "serialTap": {
      const [a, b] = monitorSides(cfg);
      const where =
        cfg.type === "serialProxy"
          ? portLabel(cfg.device.port)
          : `${portLabel(cfg.a.port)} + ${portLabel(cfg.b.port)}`;
      return `${a} ⇄ ${b} · ${where}`;
    }
    case "serialShare":
      return `${portLabel(cfg.device.port)} ⇄ ${shareNetLabel(cfg.net)}`;
    case "virtualShare":
      return `${shareNetLabel(cfg.net)} ⇄ ${portLabel(cfg.virtualPort ?? "COM")}`;
  }
}

/** Real ports held by live mock sessions. */
function busyPorts(): Set<string> {
  const out = new Set<string>();
  for (const s of sessions.values())
    if (s.info.state !== "closed")
      for (const p of transportPorts(s.info.config.transport)) out.add(p);
  return out;
}

let statsTimer: ReturnType<typeof setInterval> | null = null;
function startStats() {
  if (statsTimer) return;
  statsTimer = setInterval(() => {
    for (const s of sessions.values()) {
      const st = s.info.stats;
      st.txRate = st.txBytes - s.lastTx;
      st.rxRate = st.rxBytes - s.lastRx;
      s.lastTx = st.txBytes;
      s.lastRx = st.rxBytes;
      if (s.info.state === "connected")
        emit({ kind: "stats", session: s.info.id, stats: { ...st } });
    }
  }, 1000);
}

function stopSession(s: MockSession) {
  s.timers.forEach(clearTimeout);
  s.intervals.forEach(clearInterval);
  s.timers = [];
  s.intervals = [];
  for (const p of s.rxPending.values()) if (p.timer) clearTimeout(p.timer);
  s.rxPending.clear();
}

// ── port sharing (serial share / virtual share) ──

const fmtLine = (l: {
  baud: number;
  dataBits?: number;
  parity?: T.Parity;
  stopBits?: number;
}) =>
  `${l.baud} ${l.dataBits ?? 8}${(l.parity ?? "none") === "none" ? "N" : l.parity === "odd" ? "O" : "E"}${l.stopBits ?? 1}`;

function shareConnect(s: MockSession, peer: string) {
  if (s.info.peers.includes(peer)) return;
  s.info.peers = [...s.info.peers, peer];
  emit({ kind: "peerConnected", session: s.info.id, peer });
}

/** Answer of the shared device to bytes from the network (or injected towards it). */
function shareDeviceReply(
  s: MockSession,
  devicePort: string,
  bytes: Uint8Array,
) {
  const local = s.info.peers[0];
  if (isModbusLike(bytes)) {
    const reply = modbusReply(bytes, () => [
      2290 + Math.round(Math.random() * 30),
      517 + Math.round(Math.random() * 40),
    ]);
    if (reply)
      later(s, 14 + Math.random() * 18, () => deviceOut(s, reply, local));
    return;
  }
  if (!isText(bytes)) return;
  for (const line of new TextDecoder().decode(bytes).split(/\r\n|\r|\n/)) {
    const reply =
      line.trim().toUpperCase() === "AT+CSQ"
        ? "+CSQ: 23,99\r\n\r\nOK\r\n"
        : atReply(line);
    if (reply !== null)
      later(s, 18 + Math.random() * 30, () =>
        deviceOut(s, textBytes(reply), local),
      );
  }
  void devicePort;
}

/** Fake meter behind a device server (virtual share, client mode). */
function meterReply(line: string): string | null {
  const cmd = line.trim().toUpperCase();
  if (!cmd) return null;
  if (cmd === "MEAS?")
    return `V=${(229 + Math.random() * 2).toFixed(1)} I=${(5 + Math.random() * 0.4).toFixed(2)} P=${1150 + Math.round(Math.random() * 90)}W\r\n`;
  if (cmd === "*IDN?") return "ACME,EM-210,SN4471,2.07\r\n";
  return "ERR\r\n";
}

function startShare(s: MockSession) {
  const cfg = s.info.config.transport;
  if (cfg.type !== "serialShare" && cfg.type !== "virtualShare") return;
  const local = s.info.peers[0];
  const net = cfg.net;
  if (cfg.type === "serialShare") {
    const dev = cfg.device.port;
    const modbus = dev === METER_PORT;
    const query = (peer: string, n: number) =>
      modbus
        ? n % 4 === 3
          ? withCrc([0x01, 0x06, 0x00, 0x10, 0x00, 0x64])
          : withCrc([0x01, 0x03, 0x00, 0x00, 0x00, 0x02])
        : textBytes(
            peer.endsWith("50112") || n % 3 === 2 ? "AT\r\n" : "AT+CSQ\r\n",
          );
    const talk = (peer: string, everyMs: number, firstMs: number) => {
      let n = 0;
      const ask = () => {
        if (!s.info.peers.includes(peer)) return;
        const q = query(peer, n++);
        deviceOut(s, q, peer);
        shareDeviceReply(s, dev, q);
      };
      later(s, firstMs, ask);
      every(s, everyMs, ask);
    };
    if (net.mode === "tcpServer") {
      const lan = (net.bind ?? BIND_ALL) === BIND_ALL;
      const clients = lan
        ? ["192.168.1.20:51734", "192.168.1.31:50112"]
        : ["127.0.0.1:52011", "127.0.0.1:52014"];
      clients.slice(0, Math.max(1, net.maxClients ?? 8)).forEach((peer, i) =>
        later(s, 700 + i * 1200, () => {
          shareConnect(s, peer);
          talk(peer, i === 0 ? 2200 : 3100, 300);
        }),
      );
      if (cfg.rfc2217)
        later(s, 2600, () => {
          const who = clients[0].split(":")[0];
          emit({
            kind: "notice",
            session: s.info.id,
            message: `${who} set 9600 8E1`,
          });
          later(s, 2400, () =>
            emit({
              kind: "notice",
              session: s.info.id,
              message: `${who} set DTR on, RTS off`,
            }),
          );
        });
    } else {
      const remote = `${net.host}:${net.port}`;
      later(s, 250, () => {
        shareConnect(s, remote);
        talk(remote, 2000, 400);
      });
      if (cfg.rfc2217)
        later(s, 1800, () =>
          emit({
            kind: "notice",
            session: s.info.id,
            message: `${net.host} set ${fmtLine(cfg.device)}`,
          }),
        );
    }
    // The device also talks on its own now and then (COM3: sensor lines).
    if (dev === "COM3")
      every(s, 4000, () =>
        deviceOut(
          s,
          textBytes(
            `I (${Date.now() % 100000}) sensor: temp=${(24 + Math.random() * 3).toFixed(1)}\r\n`,
          ),
          local,
        ),
      );
    return;
  }
  // virtual share
  const line = cfg.line ?? { port: "", baud: 115200 };
  if (net.mode === "tcpClient") {
    const remote = `${net.host}:${net.port}`;
    later(s, 250, () => shareConnect(s, remote));
    let n = 0;
    every(s, 1500, () => {
      if (!s.info.peers.includes(remote)) return;
      const q = n++ % 8 === 0 ? "*IDN?\r\n" : "MEAS?\r\n";
      deviceOut(s, textBytes(q), local);
      const a = meterReply(q);
      if (a)
        later(s, 20 + Math.random() * 30, () =>
          deviceOut(s, textBytes(a), remote),
        );
    });
    if (cfg.rfc2217)
      later(s, 1300, () =>
        emit({
          kind: "notice",
          session: s.info.id,
          message: `${local} set ${fmtLine(line)} — sent to ${remote}`,
        }),
      );
  } else {
    const client =
      (net.bind ?? BIND_ALL) === BIND_ALL
        ? "192.168.1.77:50321"
        : "127.0.0.1:50321";
    later(s, 1200, () => shareConnect(s, client));
    every(s, 2500, () => {
      if (!s.info.peers.includes(client)) return;
      deviceOut(
        s,
        textBytes(
          `T=${(24 + Math.random() * 2).toFixed(1)}C H=${40 + Math.round(Math.random() * 5)}%\r\n`,
        ),
        client,
      );
      later(s, 15 + Math.random() * 20, () =>
        deviceOut(s, textBytes("ACK\r\n"), local),
      );
    });
  }
}

/** Reaction to bytes the user injected into a share. */
function shareIn(s: MockSession, bytes: Uint8Array, target?: T.Target) {
  const cfg = s.info.config.transport;
  const local = s.info.peers[0];
  const toLocal = target?.kind === "peer" && target.addr === local;
  if (cfg.type === "serialShare") {
    if (toLocal) shareDeviceReply(s, cfg.device.port, bytes);
    return;
  }
  if (
    cfg.type === "virtualShare" &&
    !toLocal &&
    cfg.net.mode === "tcpClient" &&
    isText(bytes)
  ) {
    const remote = `${cfg.net.host}:${cfg.net.port}`;
    for (const l of new TextDecoder().decode(bytes).split(/\r\n|\r|\n/)) {
      const a = meterReply(l);
      if (a)
        later(s, 20 + Math.random() * 30, () =>
          deviceOut(s, textBytes(a), remote),
        );
    }
  }
}

// ── startup sessions ──

const STARTUP_KEY = "portlab.mock.startup";
function loadStartupList(): T.StartupSession[] {
  try {
    const v = JSON.parse(
      localStorage.getItem(STARTUP_KEY) ?? "[]",
    ) as T.StartupSession[];
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
}
function saveStartupList(list: T.StartupSession[]) {
  saveLocal(STARTUP_KEY, list);
}
let startupBooted = false;
/** Like the backend: open every enabled startup session once, when the app starts. */
async function openStartupSessions() {
  if (startupBooted) return;
  startupBooted = true;
  for (const entry of loadStartupList()) {
    if (entry.enabled === false) continue;
    try {
      const id = await mockApi.openSession(entry.config);
      const s = sessions.get(id);
      if (s) s.info.startupId = entry.id;
    } catch (e) {
      console.warn("startup session failed", entry.id, e);
    }
  }
}

// ── templates / decoders ──

function ws(
  name: string,
  description: string,
  extra: Partial<T.Workspace>,
): T.Workspace {
  return {
    schema: 1,
    name,
    description,
    sessions: [],
    macros: [],
    highlights: [],
    autoResponses: [],
    decoders: [],
    layout: null,
    ...extra,
  };
}

const TEMPLATES: T.TemplateInfo[] = [
  {
    id: "at-modem",
    name: "Modem AT",
    description: "Nút gửi nhanh AT, AT+GMR, ATI; tô màu OK / ERROR.",
    source: "builtin",
    workspace: ws("Modem AT", "AT command basics", {
      macros: [
        {
          id: "m1",
          label: "AT",
          key: "F1",
          payload: { data: "AT", lineEnding: "crlf" },
        },
        {
          id: "m2",
          label: "Phiên bản",
          key: "F2",
          payload: { data: "AT+GMR", lineEnding: "crlf" },
        },
        {
          id: "m3",
          label: "ATI",
          key: "F3",
          payload: { data: "ATI", lineEnding: "crlf" },
        },
      ],
      highlights: [
        {
          id: "ok",
          pattern: "OK",
          kind: "text",
          color: "success",
          enabled: true,
        },
        {
          id: "err",
          pattern: "ERROR",
          kind: "text",
          color: "danger",
          enabled: true,
        },
      ],
    }),
  },
  {
    id: "modbus-rtu",
    name: "Modbus RTU",
    description: "Đọc thanh ghi với CRC tự động, bộ giải mã Modbus.",
    source: "builtin",
    workspace: ws("Modbus RTU", "Modbus RTU master", {
      macros: [
        {
          id: "r1",
          label: "Đọc HR 0..9",
          key: "F1",
          payload: {
            data: "01 03 00 00 00 0A",
            format: "hex",
            checksum: "crc16Modbus",
          },
        },
      ],
      decoders: ["modbus-rtu"],
    }),
  },
];

const DECODERS: T.DecoderInfo[] = [
  {
    id: "modbus-rtu",
    name: "Modbus RTU",
    description: "Modbus RTU frames with CRC-16",
    source: "builtin",
  },
  {
    id: "nmea-0183",
    name: "NMEA 0183",
    description: "GPS sentences ($GPGGA, $GPRMC…)",
    source: "builtin",
  },
];

// ── MCP (AI control) ──

const MCP_EXE = "/Applications/PortLab.app/Contents/MacOS/portlab";
type ActivityListener = (a: T.McpActivity) => void;
const mcpListeners = new Set<ActivityListener>();
let mcpClients = 0;
let mcpTimers: ReturnType<typeof setTimeout>[] = [];
let mcpRunId = 0;

function newToken(): string {
  const bytes = new Uint8Array(24);
  for (let i = 0; i < bytes.length; i++)
    bytes[i] = Math.floor(Math.random() * 256);
  return (
    "pl_" + Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")
  );
}
let mcpToken: string = (() => {
  try {
    const saved = localStorage.getItem("portlab.mock.mcpToken");
    if (saved) return saved;
  } catch {
    /* storage unavailable */
  }
  const tok = newToken();
  try {
    localStorage.setItem("portlab.mock.mcpToken", tok);
  } catch {
    /* storage unavailable */
  }
  return tok;
})();

function mcpPort(): number {
  return settings.mcpPort ?? 47820;
}

function mcpSnippets(port: number, token: string): T.McpClientSnippets {
  const url = `http://127.0.0.1:${port}/mcp`;
  return {
    claudeDesktop: JSON.stringify(
      { mcpServers: { portlab: { command: MCP_EXE, args: ["mcp"] } } },
      null,
      2,
    ),
    claudeCode: `claude mcp add portlab -- "${MCP_EXE}" mcp`,
    http: `URL:    ${url}\nHeader: Authorization: Bearer ${token}`,
  };
}

function mcpStatusNow(): T.McpStatus {
  const enabled = !!settings.mcpEnabled;
  const port = mcpPort();
  // Ports below 1024 need privileges: simulate a bind error so the error state can be demoed.
  const error =
    enabled && port < 1024
      ? `could not bind 127.0.0.1:${port}: permission denied`
      : null;
  const running = enabled && !error;
  return {
    enabled,
    running,
    url: running ? `http://127.0.0.1:${port}/mcp` : null,
    port,
    token: mcpToken,
    clients: running ? mcpClients : 0,
    error,
    exePath: MCP_EXE,
    snippets: mcpSnippets(port, mcpToken),
  };
}

function mcpAct(
  tool: string,
  ok: boolean,
  summary: string,
  session?: T.SessionId | null,
) {
  const a: T.McpActivity = {
    ts: nowUs(),
    tool,
    ok,
    summary,
    session: session ?? null,
  };
  for (const l of mcpListeners) l(a);
}

function mcpStop() {
  mcpRunId++;
  mcpTimers.forEach(clearTimeout);
  mcpTimers = [];
  mcpClients = 0;
}

/** A scripted AI assistant: connect, open COM3, query the firmware, then poll stats. */
function mcpSimulateClient() {
  mcpStop();
  if (!mcpStatusNow().running) return;
  const run = mcpRunId;
  const at = (ms: number, fn: () => void | Promise<void>) => {
    mcpTimers.push(
      setTimeout(() => {
        if (run === mcpRunId) void fn();
      }, ms),
    );
  };
  let sid: T.SessionId | null = null;
  at(3000, () => {
    mcpClients = 1;
    mcpAct(
      "list_ports",
      true,
      `${ports.length} ports: ${ports.map((p) => p.name).join(", ")}`,
    );
  });
  at(4500, async () => {
    try {
      sid = await mockApi.openSession({
        transport: { type: "serial", port: "COM3", baud: 115200 },
      });
      mcpAct("open_serial", true, `COM3 @ 115200 → #${sid}`, sid);
    } catch (e) {
      mcpAct("open_serial", false, (e as T.CoreError).message ?? String(e));
      const existing = [...sessions.values()].find(
        (s) =>
          s.info.config.transport.type === "serial" &&
          (s.info.config.transport as T.SerialConfig).port === "COM3",
      );
      if (existing) {
        sid = existing.info.id;
        mcpAct(
          "list_sessions",
          true,
          `${sessions.size} open · using #${sid} (COM3)`,
          sid,
        );
      }
    }
  });
  at(7000, async () => {
    if (sid == null || !sessions.has(sid)) return;
    const started = Date.now();
    try {
      const n = await doSend({
        session: sid,
        payload: { data: "AT+GMR", lineEnding: "crlf" },
      });
      await sleep(180);
      mcpAct(
        "send_and_wait",
        true,
        `sent "AT+GMR" (${n} B) · matched "OK" in ${Date.now() - started} ms`,
        sid,
      );
    } catch (e) {
      mcpAct(
        "send_and_wait",
        false,
        (e as T.CoreError).message ?? String(e),
        sid,
      );
    }
  });
  at(8500, () => {
    if (sid == null || !sessions.has(sid)) return;
    const n = Math.min(50, getSession(sid).log.length);
    mcpAct("read_log", true, `read ${n} frames from #${sid}`, sid);
  });
  at(10000, () => {
    if (sid == null) return;
    mcpAct(
      "wait_for",
      false,
      `timed out after 1500 ms waiting for "ready" on #${sid}`,
      sid,
    );
  });
  const poll = (ms: number) =>
    at(ms, () => {
      const s = sid != null ? sessions.get(sid) : undefined;
      if (s)
        mcpAct(
          "get_stats",
          true,
          `#${s.info.id}: rx ${s.info.stats.rxBytes} B, tx ${s.info.stats.txBytes} B`,
          s.info.id,
        );
      poll(20000);
    });
  poll(25000);
}

/** Browser stand-in for the shell's `mcp://activity` event. */
export function mockOnMcpActivity(cb: ActivityListener): () => void {
  mcpListeners.add(cb);
  return () => mcpListeners.delete(cb);
}

let mcpBooted = false;
function mcpBoot() {
  if (mcpBooted) return;
  mcpBooted = true;
  if (mcpStatusNow().running) mcpSimulateClient();
}

// ── the Api ──

export const mockApi: Api = {
  async subscribeEvents(onBatch) {
    subscriber = onBatch;
    if (!flushTimer) flushTimer = setInterval(flush, 30);
    startHotplug();
    startStats();
    await openStartupSessions();
  },

  appInfo: async () => ({
    version: "1.0.0-mock",
    dataDir: "/mock/data",
    os: MOCK_OS,
    arch: "web",
  }),

  listPorts: async () => {
    startHotplug();
    return ports.map((p) => withAlias({ ...p }));
  },

  async setPortAlias(port, name, note) {
    const p = ports.find((x) => x.name === port) ?? {
      name: port,
      kind: "unknown" as const,
      friendlyName: port.split(/[\\/]/).pop() ?? port,
    };
    const aliases = loadAliases();
    const n = name?.trim();
    if (n && n.length > 64)
      throw fail("invalidInput", "name is longer than 64 characters");
    if (n) aliases[port] = { name: n, note: note?.trim() || null };
    else delete aliases[port];
    saveAliases(aliases);
    return withAlias({ ...p });
  },

  async listPortAliases() {
    return Object.entries(loadAliases()).map(([port, a]) => ({
      key: { vid: null, pid: null, serialNumber: null, port },
      name: a.name,
      note: a.note,
      updated: Date.now() * 1000,
    }));
  },

  async detectBaud(req) {
    if (!ports.some((p) => p.name === req.port) && !isVirtualPath(req.port))
      throw fail("notFound", `${req.port} not found`);
    if (busyPorts().has(req.port))
      throw fail("portBusy", `${req.port} is open`);
    await sleep(1400);
    // COM3: confident; COM7: only a weak guess (noisy line); COM5 / PTYs: silent.
    const native =
      req.port === "COM5" || isVirtualPath(req.port)
        ? null
        : (NATIVE_BAUD[req.port] ?? null);
    const conf = req.port === "COM7" ? 0.42 : 0.94;
    const cands = req.candidates ?? [
      115200, 9600, 57600, 38400, 19200, 230400, 460800, 921600, 4800, 2400,
      1200,
    ];
    return {
      baud: native,
      confidence: native ? conf : 0,
      scores: cands.map((b) => ({
        baud: b,
        score: !native
          ? 0
          : b === native
            ? conf
            : b === 19200 && req.port === "COM7"
              ? 0.31
              : Math.random() * 0.15,
        bytes: native ? 64 : 0,
      })),
    };
  },

  async openSession(config) {
    const t = config.transport;
    await sleep(120);
    if (t.type === "serial") {
      if (!t.port) throw fail("invalidConfig", "no port selected");
      if (!ports.some((p) => p.name === t.port) && !isVirtualPath(t.port))
        throw fail("notFound", `${t.port} not found`);
      if (busyPorts().has(t.port))
        throw fail("portBusy", `${t.port} is already open`);
    } else if (t.type === "serialProxy" || t.type === "serialTap") {
      const real = transportPorts(t);
      for (const p of real) {
        if (!p) throw fail("invalidConfig", "no port selected");
        if (!ports.some((x) => x.name === p) && !isVirtualPath(p))
          throw fail("notFound", `${p} not found`);
        if (busyPorts().has(p)) throw fail("portBusy", `${p} is already open`);
      }
      if (t.type === "serialTap" && t.a.port === t.b.port)
        throw fail("invalidConfig", "adapters A and B must be different ports");
      if (t.type === "serialProxy") {
        if (IS_WIN) {
          if (!t.virtualPort)
            throw fail(
              "invalidConfig",
              "on Windows, pick the com0com port PortLab should open (e.g. CNCB0)",
            );
          if (!ports.some((x) => x.name === t.virtualPort))
            throw fail(
              "notFound",
              `${t.virtualPort} not found — is com0com installed?`,
            );
          if (busyPorts().has(t.virtualPort))
            throw fail("portBusy", `${t.virtualPort} is already open`);
        } else if (t.virtualPort && !t.virtualPort.startsWith("/")) {
          throw fail(
            "invalidConfig",
            `virtual port must be an absolute path: ${t.virtualPort}`,
          );
        }
      }
    } else if (t.type === "serialShare" || t.type === "virtualShare") {
      if (t.type === "serialShare") {
        const p = t.device.port;
        if (!p) throw fail("invalidConfig", "no port selected");
        if (!ports.some((x) => x.name === p) && !isVirtualPath(p))
          throw fail("notFound", `${p} not found`);
        if (busyPorts().has(p)) throw fail("portBusy", `${p} is already open`);
      } else if (IS_WIN) {
        if (!t.virtualPort)
          throw fail(
            "invalidConfig",
            "on Windows, pick the com0com port PortLab should open (e.g. CNCB0)",
          );
        if (!ports.some((x) => x.name === t.virtualPort))
          throw fail(
            "notFound",
            `${t.virtualPort} not found — is com0com installed?`,
          );
        if (busyPorts().has(t.virtualPort))
          throw fail("portBusy", `${t.virtualPort} is already open`);
      } else if (t.virtualPort && !t.virtualPort.startsWith("/")) {
        throw fail(
          "invalidConfig",
          `virtual port must be an absolute path: ${t.virtualPort}`,
        );
      }
      const n = t.net;
      if (n.mode === "tcpServer") {
        if (n.port === 80 || n.port === 443)
          throw fail("addressInUse", `port ${n.port} in use`);
        for (const o of sessions.values()) {
          const ot = o.info.config.transport;
          if (
            o.info.state !== "closed" &&
            (ot.type === "serialShare" ||
              ot.type === "virtualShare" ||
              ot.type === "tcpServer") &&
            ("net" in ot
              ? ot.net.mode === "tcpServer" && ot.net.port === n.port
              : ot.port === n.port)
          )
            throw fail("addressInUse", `port ${n.port} is already in use`);
        }
      } else {
        if (n.port === 1) {
          await sleep(300);
          throw fail("connectionRefused", "connection refused");
        }
        if (n.host.endsWith(".invalid"))
          throw fail("hostUnreachable", "no route to host");
      }
    } else if (t.type === "tcpClient") {
      if (t.port === 1) {
        await sleep(300);
        throw fail("connectionRefused", "connection refused");
      }
      if (t.host === "10.255.255.1") {
        await sleep(1500);
        throw fail("timeout", "connect timed out");
      }
      if (t.host.endsWith(".invalid"))
        throw fail("hostUnreachable", "no route to host");
    } else if (t.type === "tcpServer") {
      if (t.port === 80 || t.port === 443)
        throw fail("addressInUse", `port ${t.port} in use`);
    } else if (t.type === "udp") {
      if (t.localPort === 53) throw fail("addressInUse", "port 53 in use");
    }
    const id = nextId++;
    // Resolve monitor defaults the way the backend does (names, mirror, virtual port path).
    let transport: T.TransportConfig = t;
    if (t.type === "serialProxy") {
      const [appName, deviceName] = monitorSides(t);
      transport = {
        ...t,
        appName,
        deviceName,
        mirror: t.mirror ?? true,
        virtualPort: IS_WIN
          ? t.virtualPort
          : t.virtualPort || defaultVirtualPath(t.device.port),
      };
    } else if (t.type === "serialTap") {
      const [aName, bName] = monitorSides(t);
      transport = { ...t, aName, bName };
    } else if (t.type === "serialShare") {
      transport = { ...t, rfc2217: !!t.rfc2217, localName: shareLocalName(t) };
    } else if (t.type === "virtualShare") {
      transport = {
        ...t,
        rfc2217: !!t.rfc2217,
        localName: shareLocalName(t),
        line: t.line ?? { port: "", baud: 115200 },
        virtualPort: IS_WIN
          ? t.virtualPort
          : t.virtualPort || defaultNetVirtualPath(t.net),
      };
    }
    const monitorPeers =
      transport.type === "serialShare" || transport.type === "virtualShare"
        ? [shareLocalName(transport)]
        : monitorSides(transport);
    const s: MockSession = {
      info: {
        id,
        name: config.name || defaultName(transport),
        config: {
          ...config,
          transport,
          framing: config.framing ?? settings.defaultFraming,
        },
        state: "connecting",
        stats: zeroStats(),
        peers: [...monitorPeers],
      },
      seq: 0,
      log: [],
      timers: [],
      intervals: [],
      rxPending: new Map(),
      fileLog: null,
      dtr: t.type === "serial" ? (t.dtr ?? true) : false,
      rts: t.type === "serial" ? (t.rts ?? true) : false,
      lastTx: 0,
      lastRx: 0,
    };
    sessions.set(id, s);
    emit({ kind: "state", session: id, state: "connecting" });
    later(s, 150, () => {
      setState(s, "connected");
      startDevice(s);
    });
    return id;
  },

  async closeSession(id) {
    const s = getSession(id);
    stopSession(s);
    if (s.info.state !== "closed") setState(s, "closed");
    sessions.delete(id);
  },

  listSessions: async () =>
    [...sessions.values()].map((s) => structuredClone(s.info)),

  async renameSession(id, name) {
    getSession(id).info.name = name;
  },

  async setFraming(id, framing) {
    getSession(id).info.config.framing = framing;
  },

  send: (req) => doSend(req),

  async setSignals(id, dtr, rts) {
    const s = getSession(id);
    if (s.info.config.transport.type !== "serial")
      throw fail(
        "invalidInput",
        "not a serial session (monitors have no signals to drive)",
      );
    if (dtr !== null) s.dtr = dtr;
    if (rts !== null) s.rts = rts;
    emit({
      kind: "signals",
      session: id,
      signals: { cts: s.rts, dsr: s.dtr, cd: s.dtr && s.rts, ri: false },
    });
  },

  async sendBreak(id) {
    getSession(id);
  },

  async startRepeat(req) {
    getSession(req.send.session);
    if (!encodePayload(req.send.payload).ok)
      throw fail("invalidInput", "invalid payload");
    const job = nextJob++;
    let left = req.count ?? Infinity;
    const tick = () => {
      if (left-- <= 0 || !sessions.has(req.send.session)) {
        clearInterval(timer);
        repeats.delete(job);
        emit({ kind: "repeatDone", job });
        return;
      }
      doSend(req.send).catch(() => {
        clearInterval(timer);
        repeats.delete(job);
        emit({ kind: "repeatDone", job });
      });
    };
    const timer = setInterval(tick, Math.max(10, req.intervalMs));
    repeats.set(job, timer);
    tick();
    return job;
  },

  async stopRepeat(job) {
    const t = repeats.get(job);
    if (t) clearInterval(t);
    repeats.delete(job);
  },

  async sendFile(req) {
    const s = getSession(req.session);
    if (s.info.state !== "connected")
      throw fail("disconnected", "session is not connected");
    const job = nextJob++;
    const name = req.path.split(/[\\/]/).pop() ?? req.path;
    const chunks = Array.from({ length: 5 }, (_, i) =>
      textBytes(`# ${name} — chunk ${i + 1}/5\n`),
    );
    chunks.forEach((c, i) =>
      later(s, (req.delayMs ?? 20) * i + 10, () => pushFrame(s, "tx", c)),
    );
    later(s, (req.delayMs ?? 20) * chunks.length + 20, () =>
      emit({ kind: "repeatDone", job }),
    );
    return job;
  },

  async logQuery(q) {
    const s = getSession(q.session);
    let list = s.log;
    if (q.afterSeq != null) list = list.filter((f) => f.seq > q.afterSeq!);
    if (q.beforeSeq != null) list = list.filter((f) => f.seq < q.beforeSeq!);
    if (q.filter) {
      const m = makeMatcher(
        q.filter.pattern,
        q.filter.kind ?? "text",
        q.filter.caseSensitive ?? false,
      );
      const dir = q.filter.dir;
      list = list.filter((f) => {
        if (dir && f.dir !== dir) return false;
        if (!m) return true;
        const bytes = b64ToBytes(f.data);
        return m(bytesToText(bytes), bytes);
      });
    }
    return q.afterSeq != null
      ? list.slice(0, q.limit)
      : list.slice(Math.max(0, list.length - q.limit));
  },

  async logClear(id) {
    getSession(id).log = [];
  },

  async logExport(id) {
    return getSession(id).log.length;
  },

  async startFileLog(id, path) {
    getSession(id).fileLog = path;
  },

  async stopFileLog(id) {
    getSession(id).fileLog = null;
  },

  fileLogPath: async (id) => getSession(id).fileLog,

  getSettings: async () => structuredClone(settings),

  async setSettings(next) {
    settings = structuredClone(next);
    saveLocal("portlab.mock.settings", settings);
  },

  getProfile: async (key) => profiles.get(profileKey(key)) ?? null,

  async saveProfile(profile) {
    profiles.set(profileKey(profile.key), profile);
    saveLocal("portlab.mock.profiles", Object.fromEntries(profiles));
  },

  async loadWorkspace(path) {
    const saved = mockFiles()[path];
    if (saved) return structuredClone(saved);
    if (path.endsWith("/autosave.portlab.json"))
      throw fail("notFound", `${path} not found`);
    const name =
      path
        .split(/[\\/]/)
        .pop()
        ?.replace(/\.json$/i, "") ?? "Workspace";
    return ws(name, "", {});
  },

  async saveWorkspace(path, workspace) {
    const files = mockFiles();
    files[path] = structuredClone(workspace);
    try {
      localStorage.setItem(MOCK_FILES_KEY, JSON.stringify(files));
    } catch {
      /* storage unavailable */
    }
  },

  workspacesDir: async () => "/mock/workspaces",

  listTemplates: async () => structuredClone(TEMPLATES),

  async setAutoResponses(rules) {
    autoResponses = structuredClone(rules);
  },

  getAutoResponses: async () => structuredClone(autoResponses),

  async startBridge(config) {
    getSession(config.a);
    getSession(config.b);
    if (config.a === config.b)
      throw fail("invalidInput", "cannot bridge a session to itself");
    const id = nextJob++;
    bridges.set(id, { id, config, bytesAToB: 0, bytesBToA: 0 });
    return id;
  },

  async stopBridge(id) {
    if (bridges.delete(id))
      emit({ kind: "bridgeStopped", id, reason: "stopped" });
  },

  listBridges: async () => structuredClone([...bridges.values()]),

  async runScript(req) {
    const runId = nextJob++;
    const name = req.name ?? "script.js";
    const started = Date.now();
    const log = (level: T.LogLevel, message: string, at: number) =>
      setTimeout(() => emit({ kind: "scriptLog", runId, level, message }), at);
    log("info", `▶ ${name}`, 50);
    log("debug", 'send("AT\\r\\n")', 300);
    log("info", 'waitFor("OK") ✓', 700);
    log("warn", "no session selected, using the active one", 900);
    setTimeout(() => {
      emit({
        kind: "scriptDone",
        result: {
          runId,
          ok: true,
          passed: 2,
          failed: 0,
          durationMs: Date.now() - started,
          error: null,
        },
      });
    }, 1200);
    return runId;
  },

  async stopScript() {},

  listDecoders: async () => structuredClone(DECODERS),

  async decode(decoder, data) {
    const bytes = b64ToBytes(data);
    if (decoder === "modbus-rtu") {
      if (bytes.length < 4)
        return {
          decoder,
          summary: "Frame too short",
          valid: false,
          fields: [],
        };
      return {
        decoder,
        summary: `Slave ${bytes[0]} · function 0x${bytes[1].toString(16).padStart(2, "0")}`,
        valid: true,
        fields: [
          { name: "Slave", value: String(bytes[0]), start: 0, end: 1 },
          {
            name: "Function",
            value: `0x${bytes[1].toString(16).padStart(2, "0")}`,
            start: 1,
            end: 2,
          },
          {
            name: "Data",
            value: `${bytes.length - 4} bytes`,
            start: 2,
            end: bytes.length - 2,
          },
          {
            name: "CRC",
            value: "ok",
            start: bytes.length - 2,
            end: bytes.length,
            ok: true,
          },
        ],
      };
    }
    const text = bytesToText(bytes);
    return {
      decoder,
      summary: text.slice(0, 40),
      valid: text.startsWith("$"),
      fields: [],
    };
  },

  listPlugins: async () => [],
  reloadPlugins: async () => [],
  async readPluginScript() {
    throw fail("notFound", "no plugins in the mock backend");
  },
  pluginsDir: async () => "/mock/plugins",

  listStartupSessions: async () => structuredClone(loadStartupList()),

  async saveStartupSession(entry, link) {
    if (!entry.id) throw fail("invalidInput", "startup entry needs an id");
    const list = loadStartupList().filter((e) => e.id !== entry.id);
    list.push(structuredClone({ ...entry, enabled: entry.enabled !== false }));
    saveStartupList(list);
    if (link != null) {
      for (const o of sessions.values())
        if (o.info.startupId === entry.id) o.info.startupId = null;
      const s = sessions.get(link);
      if (s) s.info.startupId = entry.id;
    }
  },

  async removeStartupSession(id) {
    saveStartupList(loadStartupList().filter((e) => e.id !== id));
    for (const o of sessions.values())
      if (o.info.startupId === id) o.info.startupId = null;
  },

  async mcpStatus() {
    mcpBoot();
    return mcpStatusNow();
  },
  async mcpSetEnabled(enabled) {
    mcpBooted = true;
    await sleep(150);
    settings = { ...settings, mcpEnabled: enabled, mcpPort: mcpPort() };
    saveLocal("portlab.mock.settings", settings);
    if (enabled) mcpSimulateClient();
    else mcpStop();
    return mcpStatusNow();
  },
  async mcpRegenerateToken() {
    mcpToken = newToken();
    try {
      localStorage.setItem("portlab.mock.mcpToken", mcpToken);
    } catch {
      /* storage unavailable */
    }
    // Existing clients are dropped; the scripted one reconnects with the new token.
    if (mcpStatusNow().running) mcpSimulateClient();
    return mcpStatusNow();
  },

  writeTextFile: async () => {},
};

function profileKey(k: T.DeviceKey): string {
  return k.vid != null && k.pid != null
    ? `${k.vid}:${k.pid}:${k.serialNumber ?? ""}`
    : `port:${k.port ?? ""}`;
}
