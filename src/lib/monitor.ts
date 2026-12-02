// Pure logic for Monitor sessions (serial proxy / hardware tap): side names and colors,
// frame routes ("App → Device"), start-form validation and config builders.
import { portDisplayName } from "./portName";
import type {
  FlowControl,
  Parity,
  PortInfo,
  SerialConfig,
  SerialProxyConfig,
  SerialTapConfig,
  TransportConfig,
} from "../api/types";

export type MonitorKind = "proxy" | "tap";
export type OsFamily = "mac" | "linux" | "windows" | "other";

export const DEFAULT_APP_NAME = "App";
export const DEFAULT_DEVICE_NAME = "Device";
export const DEFAULT_A_NAME = "A";
export const DEFAULT_B_NAME = "B";

/** Stable colors: side 1 (App / A) and side 2 (Device / B). Token names from tokens.css. */
export const SIDE_COLORS = ["teal", "purple"] as const;
export type SideColor = (typeof SIDE_COLORS)[number];

export function monitorKind(
  tr: TransportConfig | null | undefined,
): MonitorKind | null {
  if (!tr) return null;
  if (tr.type === "serialProxy") return "proxy";
  if (tr.type === "serialTap") return "tap";
  return null;
}

export function isMonitor(tr: TransportConfig | null | undefined): boolean {
  return monitorKind(tr) != null;
}

const nameOr = (v: string | null | undefined, d: string) =>
  v && v.trim() ? v.trim() : d;

/** The two side names, [side 1, side 2] = [App, Device] or [A, B]. Empty for other transports. */
export function monitorSides(
  tr: TransportConfig | null | undefined,
): [string, string] | [] {
  if (!tr) return [];
  if (tr.type === "serialProxy")
    return [
      nameOr(tr.appName, DEFAULT_APP_NAME),
      nameOr(tr.deviceName, DEFAULT_DEVICE_NAME),
    ];
  if (tr.type === "serialTap")
    return [nameOr(tr.aName, DEFAULT_A_NAME), nameOr(tr.bName, DEFAULT_B_NAME)];
  return [];
}

/** 0 = side 1, 1 = side 2, -1 = unknown peer. */
export function sideIndex(
  peer: string | undefined,
  sides: readonly string[],
): 0 | 1 | -1 {
  if (peer == null || sides.length < 2) return -1;
  if (peer === sides[0]) return 0;
  if (peer === sides[1]) return 1;
  return -1;
}

export function sideColor(index: number): SideColor | null {
  return index === 0 || index === 1 ? SIDE_COLORS[index] : null;
}

export interface FrameRoute {
  /** Side that sent the bytes; null = injected by the user (PortLab). */
  from: string | null;
  to: string;
  /** Color of the sending side (RX) or of the target side (injected TX). */
  color: SideColor | null;
  injected: boolean;
}

/**
 * Route of a monitor frame. RX frames carry `peer` = the side that sent them (they go to the
 * other side); TX frames are bytes the user injected, `peer` = the target side.
 */
export function frameRoute(
  dir: "tx" | "rx",
  peer: string | undefined,
  sides: readonly string[],
): FrameRoute | null {
  if (sides.length < 2) return null;
  const i = sideIndex(peer, sides);
  if (dir === "rx") {
    if (i < 0)
      return peer
        ? { from: peer, to: "?", color: null, injected: false }
        : null;
    return {
      from: sides[i],
      to: sides[1 - i],
      color: sideColor(i),
      injected: false,
    };
  }
  // Injected bytes without an explicit target go to the device side.
  const to = i < 0 ? sides[1] : sides[i];
  return { from: null, to, color: sideColor(i < 0 ? 1 : i), injected: true };
}

/** Width (in characters) for the route column so data columns line up. */
export function routeWidth(
  sides: readonly string[],
  injectedLabel: string,
): number {
  if (sides.length < 2) return 0;
  const longest = Math.max(sides[0].length, sides[1].length);
  return Math.max(longest * 2, injectedLabel.length + longest) + 3;
}

/** Real ports a transport holds open (for "in use" checks). */
export function transportPorts(tr: TransportConfig): string[] {
  switch (tr.type) {
    case "serial":
      return [tr.port];
    case "serialProxy":
      return [tr.device.port];
    case "serialTap":
      return [tr.a.port, tr.b.port];
    case "serialShare":
      return [tr.device.port];
    case "virtualShare":
      // Windows: the com0com end PortLab opens is a real COM port.
      return tr.virtualPort && !tr.virtualPort.startsWith("/") ? [tr.virtualPort] : [];
    default:
      return [];
  }
}

/** Last path component: "/dev/cu.usbserial-0001" → "cu.usbserial-0001", "COM3" → "COM3". */
export function portBasename(port: string): string {
  const parts = port.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? port;
}

/** Default PTY symlink on macOS/Linux (mirrors the backend's default). */
export function defaultVirtualPath(devicePort: string): string {
  const base = portBasename(devicePort).replace(/[^\w.-]+/g, "_");
  return `/tmp/portlab-${base || "port"}`;
}

export function osFamily(os: string | null | undefined): OsFamily {
  const s = (os ?? "").toLowerCase();
  if (s === "macos" || s === "darwin" || s.includes("mac")) return "mac";
  if (s === "windows" || s.startsWith("win")) return "windows";
  if (s === "linux" || s.includes("bsd") || s === "android") return "linux";
  return "other";
}

/** com0com ports (CNCA0/CNCB0... or pairs renamed to COMx, reported as virtual / chip "com0com"). */
export function isCom0comPort(p: PortInfo): boolean {
  if (
    /com0com/i.test(p.chip ?? "") ||
    /com0com/i.test(p.manufacturer ?? "") ||
    /com0com/i.test(p.friendlyName)
  )
    return true;
  return /^CNC[AB]\d+$/i.test(p.name);
}

/** Virtual port shown to the user: a path the program opens (macOS/Linux), or null on Windows. */
export function programPortPath(tr: TransportConfig): string | null {
  if (tr.type !== "serialProxy" || !tr.virtualPort) return null;
  return tr.virtualPort.startsWith("/") ? tr.virtualPort : null;
}

// ── start form ──

export interface LineSettings {
  baud: string;
  dataBits: number;
  parity: Parity;
  stopBits: number;
  flow: FlowControl;
}

export interface ProxyForm extends LineSettings {
  device: string | null;
  appName: string;
  deviceName: string;
  mirror: boolean;
  /** macOS/Linux symlink path; "" = default. */
  virtualPath: string;
  /** Windows com0com partner port (e.g. "CNCB0"). */
  winPort: string;
}

export interface TapForm extends LineSettings {
  a: string | null;
  b: string | null;
  aName: string;
  bName: string;
}

export type MonitorField =
  | "device"
  | "virtualPort"
  | "appName"
  | "deviceName"
  | "baud"
  | "a"
  | "b"
  | "aName"
  | "bName";

/** i18n keys by field; empty = valid. */
export type MonitorErrors = Partial<Record<MonitorField, string>>;

function baudError(v: string): string | null {
  const s = v.trim();
  if (!/^\d+$/.test(s)) return "valid.baudInvalid";
  const n = Number(s);
  return n < 50 || n > 20_000_000 ? "valid.baudInvalid" : null;
}

function namesErrors(
  a: string,
  b: string,
  ka: MonitorField,
  kb: MonitorField,
  e: MonitorErrors,
) {
  if (!a.trim()) e[ka] = "mon.err.nameRequired";
  if (!b.trim()) e[kb] = "mon.err.nameRequired";
  if (a.trim() && b.trim() && a.trim().toLowerCase() === b.trim().toLowerCase())
    e[kb] = "mon.err.nameSame";
}

export function validateProxy(f: ProxyForm, os: OsFamily): MonitorErrors {
  const e: MonitorErrors = {};
  if (!f.device) e.device = "mon.err.pickDevice";
  const be = baudError(f.baud);
  if (be) e.baud = be;
  namesErrors(f.appName, f.deviceName, "appName", "deviceName", e);
  if (os === "windows") {
    const w = f.winPort.trim();
    if (!w) e.virtualPort = "mon.err.pickVirtual";
    else if (f.device && w.toLowerCase() === f.device.toLowerCase())
      e.virtualPort = "mon.err.virtualIsDevice";
  } else {
    const p = f.virtualPath.trim();
    if (p && !p.startsWith("/")) e.virtualPort = "mon.err.pathAbsolute";
    else if (p && /\s/.test(p)) e.virtualPort = "mon.err.pathSpaces";
    else if (p && f.device && p === f.device)
      e.virtualPort = "mon.err.virtualIsDevice";
  }
  return e;
}

export function validateTap(f: TapForm): MonitorErrors {
  const e: MonitorErrors = {};
  if (!f.a) e.a = "mon.err.pickAdapter";
  if (!f.b) e.b = "mon.err.pickAdapter";
  if (f.a && f.b && f.a === f.b) e.b = "mon.err.samePort";
  const be = baudError(f.baud);
  if (be) e.baud = be;
  namesErrors(f.aName, f.bName, "aName", "bName", e);
  return e;
}

function lineConfig(port: string, l: LineSettings): SerialConfig {
  return {
    port,
    baud: Number(l.baud),
    dataBits: l.dataBits,
    parity: l.parity,
    stopBits: l.stopBits,
    flow: l.flow,
  };
}

/** Call only when validateProxy returned no errors. */
export function buildProxyTransport(
  f: ProxyForm,
  os: OsFamily,
): { type: "serialProxy" } & SerialProxyConfig {
  const virtualPort =
    os === "windows" ? f.winPort.trim() : f.virtualPath.trim() || null;
  return {
    type: "serialProxy",
    device: lineConfig(f.device ?? "", f),
    virtualPort,
    appName: f.appName.trim(),
    deviceName: f.deviceName.trim(),
    mirror: f.mirror,
  };
}

/** Call only when validateTap returned no errors. */
export function buildTapTransport(
  f: TapForm,
): { type: "serialTap" } & SerialTapConfig {
  return {
    type: "serialTap",
    a: lineConfig(f.a ?? "", f),
    b: lineConfig(f.b ?? "", f),
    aName: f.aName.trim(),
    bName: f.bName.trim(),
  };
}

/** Tab name: "App ⇄ Device · ESP32 (CP2102)" / "A ⇄ B · COM3 + COM5". */
export function monitorTitle(
  tr: TransportConfig,
  ports: readonly PortInfo[],
): string {
  const sides = monitorSides(tr);
  const friendly = (p: string) => {
    const port = ports.find((x) => x.name === p);
    return port ? portDisplayName(port) : portBasename(p);
  };
  if (tr.type === "serialProxy")
    return `${sides[0]} ⇄ ${sides[1]} · ${friendly(tr.device.port)}`;
  if (tr.type === "serialTap")
    return `${sides[0]} ⇄ ${sides[1]} · ${portBasename(tr.a.port)} + ${portBasename(tr.b.port)}`;
  return "";
}

// ── log filter ──

/** "all", frames sent by side 1 / side 2, or bytes injected by the user. */
export type SideFilter = "all" | "side0" | "side1" | "injected";

export function sideFilterOptions(kind: MonitorKind | null): SideFilter[] {
  if (kind === "proxy") return ["all", "side0", "side1", "injected"];
  if (kind === "tap") return ["all", "side0", "side1"];
  return ["all"];
}

export function matchesSideFilter(
  dir: "tx" | "rx",
  peer: string | undefined,
  filter: SideFilter,
  sides: readonly string[],
): boolean {
  switch (filter) {
    case "all":
      return true;
    case "injected":
      return dir === "tx";
    case "side0":
      return dir === "rx" && sides.length > 1 && peer === sides[0];
    case "side1":
      return dir === "rx" && sides.length > 1 && peer === sides[1];
  }
}

/** Send target of a proxy session: the chosen side, else the device side (default). */
export function proxyTarget(
  pref: string,
  sides: readonly [string, string],
): { kind: "peer"; addr: string } {
  return {
    kind: "peer",
    addr: pref === sides[0] || pref === sides[1] ? pref : sides[1],
  };
}
