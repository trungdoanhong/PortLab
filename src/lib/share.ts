// Pure logic for port sharing sessions: COM → network (`serialShare`) and network → virtual
// COM (`virtualShare`). Local side name, network labels, frame routes, peer colors, send
// targets, log filters, start-form validation and config builders.
import { validateHost, validatePort } from "./validate";
import { portBasename, type LineSettings, type OsFamily } from "./monitor";
import { portDisplayName } from "./portName";
import type {
  PortInfo,
  SerialConfig,
  SerialShareConfig,
  ShareNet,
  Target,
  TransportConfig,
  VirtualShareConfig,
} from "../api/types";

/** "com" = a real port shared on the network; "virtual" = a virtual port backed by the network. */
export type ShareKind = "com" | "virtual";
export type ShareRole = "server" | "client";

export const DEFAULT_SHARE_LOCAL = "Device";
export const DEFAULT_VSHARE_LOCAL = "Program";
export const DEFAULT_SHARE_SERVER_PORT = 5000;
export const DEFAULT_VSHARE_PORT = 4001;
export const DEFAULT_MAX_CLIENTS = 8;
export const MAX_CLIENTS_LIMIT = 64;
export const BIND_ALL = "0.0.0.0";
export const BIND_LOCAL = "127.0.0.1";

type ShareTransport =
  | ({ type: "serialShare" } & SerialShareConfig)
  | ({ type: "virtualShare" } & VirtualShareConfig);

export function shareKind(tr: TransportConfig | null | undefined): ShareKind | null {
  if (!tr) return null;
  if (tr.type === "serialShare") return "com";
  if (tr.type === "virtualShare") return "virtual";
  return null;
}

export function isShare(tr: TransportConfig | null | undefined): tr is ShareTransport {
  return shareKind(tr) != null;
}

/** Name of the local side: "Device" (serial share) / "Program" (virtual share) unless renamed. */
export function shareLocalName(tr: TransportConfig | null | undefined): string {
  if (!tr || !isShare(tr)) return "";
  const n = tr.localName?.trim();
  if (n) return n;
  return tr.type === "serialShare" ? DEFAULT_SHARE_LOCAL : DEFAULT_VSHARE_LOCAL;
}

export function shareRole(net: ShareNet): ShareRole {
  return net.mode === "tcpServer" ? "server" : "client";
}

/** Host as written in an address: IPv6 literals get brackets. */
function hostForAddr(host: string): string {
  const h = host.trim();
  return h.includes(":") && !h.startsWith("[") ? `[${h}]` : h;
}

/** "TCP :5000" (all interfaces), "TCP 127.0.0.1:5000", or "192.168.1.50:4001" (client). */
export function shareNetLabel(net: ShareNet): string {
  if (net.mode === "tcpServer") {
    const bind = net.bind?.trim() || BIND_ALL;
    return bind === BIND_ALL || bind === "::" ? `TCP :${net.port}` : `TCP ${hostForAddr(bind)}:${net.port}`;
  }
  return `${hostForAddr(net.host)}:${net.port}`;
}

/**
 * Address a program on this computer can use to reach the share ("localhost:5000"), or the
 * remote ("192.168.1.50:4001") in client mode. With RFC 2217, a pyserial-style URL.
 */
export function shareCopyAddress(net: ShareNet, rfc2217 = false): string {
  let addr: string;
  if (net.mode === "tcpServer") {
    const bind = net.bind?.trim() || BIND_ALL;
    addr = `${bind === BIND_ALL || bind === "::" ? "localhost" : hostForAddr(bind)}:${net.port}`;
  } else addr = `${hostForAddr(net.host)}:${net.port}`;
  return rfc2217 ? `rfc2217://${addr}` : addr;
}

function pathPart(s: string): string {
  return s.trim().replace(/[^\w.-]+/g, "_").replace(/^_+|_+$/g, "");
}

/**
 * Default virtual port path on macOS/Linux (mirrors the backend): `/tmp/portlab-net-<host>-<port>`
 * when connecting to a server, `/tmp/portlab-net-<port>` when waiting for connections.
 */
export function defaultNetVirtualPath(net: ShareNet): string {
  if (net.mode === "tcpServer") return `/tmp/portlab-net-${net.port}`;
  const host = pathPart(net.host) || "host";
  return `/tmp/portlab-net-${host}-${net.port}`;
}

/** Virtual port path the program must open (macOS/Linux), or null (Windows / not a virtual share). */
export function shareVirtualPath(tr: TransportConfig | null | undefined): string | null {
  if (!tr || tr.type !== "virtualShare" || !tr.virtualPort) return null;
  return tr.virtualPort.startsWith("/") ? tr.virtualPort : null;
}

/** Local end of the share as shown in chips: "COM3", "/tmp/portlab-net-…", "CNCB0". */
export function shareLocalLabel(tr: ShareTransport): string {
  if (tr.type === "serialShare") return portBasename(tr.device.port);
  return tr.virtualPort?.trim() || "";
}

/** Network peers (everything in `SessionInfo.peers` except the local side). */
export function shareNetPeers(peers: readonly string[], local: string): string[] {
  return peers.filter((p) => p !== local);
}

/** Tab name: "ESP32 (CP2102) ⇄ TCP :5000" / "192.168.1.50:4001 ⇄ portlab-net-192.168.1.50-4001". */
export function shareTitle(tr: TransportConfig, ports: readonly PortInfo[] = []): string {
  if (tr.type === "serialShare") {
    const p = ports.find((x) => x.name === tr.device.port);
    return `${p ? portDisplayName(p) : portBasename(tr.device.port)} ⇄ ${shareNetLabel(tr.net)}`;
  }
  if (tr.type === "virtualShare") {
    // Network side first: the default path repeats the address, and tabs truncate the end.
    const v = tr.virtualPort?.trim();
    return `${shareNetLabel(tr.net)} ⇄ ${v ? portBasename(v) : "COM"}`;
  }
  return "";
}

// ── colors & routes ──

/** Local side color (same as a monitor's first side). Network peers use SHARE_PEER_COLORS. */
export const SHARE_LOCAL_COLOR = "teal";
export const SHARE_ALL_COLOR = "accent";
export const SHARE_PEER_COLORS = ["accent", "purple", "pink", "warning"] as const;
export type ShareColor = typeof SHARE_LOCAL_COLOR | (typeof SHARE_PEER_COLORS)[number];

/** Stable color of a network peer (never the local side's color). */
export function sharePeerColor(peer: string): (typeof SHARE_PEER_COLORS)[number] {
  let h = 0;
  for (let i = 0; i < peer.length; i++) h = (h * 31 + peer.charCodeAt(i)) | 0;
  return SHARE_PEER_COLORS[Math.abs(h) % SHARE_PEER_COLORS.length];
}

export function shareColorOf(peer: string, local: string): ShareColor {
  return peer === local ? SHARE_LOCAL_COLOR : sharePeerColor(peer);
}

export interface ShareRoute {
  /** Sender; null = injected by the user. */
  from: string | null;
  to: string;
  color: ShareColor;
  injected: boolean;
}

/**
 * Route of a share frame. RX: `peer` sent it — the local side's bytes go to the network
 * (`netLabel`: "clients" or the remote address), a network peer's bytes go to the local side.
 * TX: bytes the user injected, `peer` = target (none = every network peer).
 */
export function shareRoute(dir: "tx" | "rx", peer: string | undefined, local: string, netLabel: string): ShareRoute {
  if (dir === "rx") {
    if (!peer || peer === local) return { from: local, to: netLabel, color: SHARE_LOCAL_COLOR, injected: false };
    return { from: peer, to: local, color: sharePeerColor(peer), injected: false };
  }
  if (peer === local) return { from: null, to: local, color: SHARE_LOCAL_COLOR, injected: true };
  if (peer) return { from: null, to: peer, color: sharePeerColor(peer), injected: true };
  return { from: null, to: netLabel, color: SHARE_ALL_COLOR, injected: true };
}

/** Route column width (characters), capped so long addresses don't eat the data column. */
export function shareRouteWidth(local: string, peers: readonly string[], netLabel: string, youLabel: string): number {
  const net = [netLabel, ...peers].reduce((m, p) => Math.max(m, p.length), 0);
  const from = Math.max(local.length, youLabel.length, ...peers.map((p) => p.length));
  return Math.min(48, Math.max(from + Math.max(net, local.length), 12) + 3);
}

// ── log filter ──

/** "all", frames sent by the local side / by any network peer / by one peer, or injected. */
export type ShareFilter = "all" | "local" | "network" | "injected" | `peer:${string}`;

export function shareFilterOptions(peers: readonly string[], local: string): ShareFilter[] {
  const net = shareNetPeers(peers, local);
  const out: ShareFilter[] = ["all", "local", "network"];
  if (net.length > 1) for (const p of net) out.push(`peer:${p}`);
  out.push("injected");
  return out;
}

export function matchesShareFilter(dir: "tx" | "rx", peer: string | undefined, filter: string, local: string): boolean {
  if (filter === "all") return true;
  if (filter === "injected") return dir === "tx";
  if (dir !== "rx") return false;
  const fromLocal = !peer || peer === local;
  if (filter === "local") return fromLocal;
  if (filter === "network") return !fromLocal;
  if (filter.startsWith("peer:")) return peer === filter.slice(5);
  return true;
}

// ── send target ──

/** Send-bar preference meaning "the local side" (its name can change). */
export const LOCAL_TARGET = "@local";

/** Default target = "the device": the serial device (COM share) or the remote (virtual share). */
export function defaultShareTargetPref(kind: ShareKind): string {
  return kind === "com" ? LOCAL_TARGET : "all";
}

/** Resolve the send-bar preference ("@local", "all" or a peer address) to a Target. */
export function shareTarget(pref: string, kind: ShareKind, local: string, peers: readonly string[]): Target {
  const net = shareNetPeers(peers, local);
  if (pref === LOCAL_TARGET || (pref === local && local)) return { kind: "peer", addr: local };
  if (pref === "all") return { kind: "all" };
  if (net.includes(pref)) return { kind: "peer", addr: pref };
  return defaultShareTargetPref(kind) === LOCAL_TARGET ? { kind: "peer", addr: local } : { kind: "all" };
}

/** Value of the target <select> for a resolved target. */
export function shareTargetValue(target: Target, local: string): string {
  if (target.kind === "all") return "all";
  return target.addr === local ? LOCAL_TARGET : target.addr;
}

// ── start form ──

export interface ShareNetForm {
  role: ShareRole;
  /** server */
  listenPort: string;
  bind: string;
  maxClients: string;
  /** client */
  host: string;
  port: string;
}

export interface ComShareForm extends LineSettings {
  device: string | null;
  net: ShareNetForm;
  rfc2217: boolean;
  localName: string;
}

export interface VirtualShareForm extends LineSettings {
  net: ShareNetForm;
  rfc2217: boolean;
  localName: string;
  /** macOS/Linux path; "" = default. */
  virtualPath: string;
  /** Windows com0com port PortLab opens (the program opens its partner). */
  winPort: string;
}

export type ShareField =
  | "device"
  | "baud"
  | "listenPort"
  | "maxClients"
  | "host"
  | "port"
  | "virtualPort"
  | "localName";

/** i18n keys by field; empty = valid. */
export type ShareErrors = Partial<Record<ShareField, string>>;

function baudError(v: string): string | null {
  const s = v.trim();
  if (!/^\d+$/.test(s)) return "valid.baudInvalid";
  const n = Number(s);
  return n < 50 || n > 20_000_000 ? "valid.baudInvalid" : null;
}

function netErrors(n: ShareNetForm, e: ShareErrors) {
  if (n.role === "server") {
    const pe = validatePort(n.listenPort);
    if (pe) e.listenPort = pe;
    const m = n.maxClients.trim();
    if (m && (!/^\d+$/.test(m) || Number(m) < 1 || Number(m) > MAX_CLIENTS_LIMIT)) e.maxClients = "share.err.maxClients";
  } else {
    const he = validateHost(n.host);
    if (he) e.host = he;
    const pe = validatePort(n.port);
    if (pe) e.port = pe;
  }
}

/** Empty = the default name. It must not look like a network address or a target keyword. */
function localNameError(v: string, e: ShareErrors) {
  const s = v.trim();
  if (/^[\d.]+:\d+$/.test(s) || /^\[.*\]:\d+$/.test(s) || s === "all" || s === LOCAL_TARGET)
    e.localName = "share.err.nameReserved";
}

export function validateComShare(f: ComShareForm): ShareErrors {
  const e: ShareErrors = {};
  if (!f.device) e.device = "share.err.pickDevice";
  const be = baudError(f.baud);
  if (be) e.baud = be;
  netErrors(f.net, e);
  localNameError(f.localName, e);
  return e;
}

export function validateVirtualShare(f: VirtualShareForm, os: OsFamily): ShareErrors {
  const e: ShareErrors = {};
  const be = baudError(f.baud);
  if (be) e.baud = be;
  netErrors(f.net, e);
  localNameError(f.localName, e);
  if (os === "windows") {
    if (!f.winPort.trim()) e.virtualPort = "mon.err.pickVirtual";
  } else {
    const p = f.virtualPath.trim();
    if (p && !p.startsWith("/")) e.virtualPort = "share.err.pathAbsolute";
    else if (p && /\s/.test(p)) e.virtualPort = "mon.err.pathSpaces";
  }
  return e;
}

/** Network side config from the form. Call only when the form validated. */
export function buildShareNet(n: ShareNetForm): ShareNet {
  if (n.role === "server") {
    const m = n.maxClients.trim();
    return {
      mode: "tcpServer",
      bind: n.bind || BIND_ALL,
      port: Number(n.listenPort),
      maxClients: m ? Number(m) : DEFAULT_MAX_CLIENTS,
    };
  }
  return { mode: "tcpClient", host: n.host.trim(), port: Number(n.port) };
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

/** Call only when validateComShare returned no errors. */
export function buildComShareTransport(f: ComShareForm): { type: "serialShare" } & SerialShareConfig {
  return {
    type: "serialShare",
    device: lineConfig(f.device ?? "", f),
    net: buildShareNet(f.net),
    rfc2217: f.rfc2217,
    localName: f.localName.trim() || DEFAULT_SHARE_LOCAL,
  };
}

/**
 * Call only when validateVirtualShare returned no errors. On macOS/Linux an empty path means
 * the default for the network side (sent explicitly so the UI shows what gets created).
 */
export function buildVirtualShareTransport(
  f: VirtualShareForm,
  os: OsFamily,
): { type: "virtualShare" } & VirtualShareConfig {
  const net = buildShareNet(f.net);
  const virtualPort = os === "windows" ? f.winPort.trim() : f.virtualPath.trim() || defaultNetVirtualPath(net);
  return {
    type: "virtualShare",
    virtualPort,
    line: lineConfig("", f),
    net,
    rfc2217: f.rfc2217,
    localName: f.localName.trim() || DEFAULT_VSHARE_LOCAL,
  };
}

/** Default virtual path for the form's current network side (invalid ports fall back to the default). */
export function formVirtualPath(n: ShareNetForm): string {
  const num = (s: string, d: number) => (/^\d+$/.test(s.trim()) ? Number(s.trim()) : d);
  return n.role === "server"
    ? defaultNetVirtualPath({ mode: "tcpServer", port: num(n.listenPort, DEFAULT_VSHARE_PORT) })
    : defaultNetVirtualPath({ mode: "tcpClient", host: n.host, port: num(n.port, DEFAULT_VSHARE_PORT) });
}

/** Random id for a startup entry. */
export function newStartupId(): string {
  const c = globalThis.crypto as Crypto | undefined;
  if (c?.randomUUID) return c.randomUUID();
  return `st-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}
