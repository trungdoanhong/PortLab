// Mirror of crates/portlab-core/src/types.rs — change both together.
// Byte payloads (`Frame.data`) travel as base64 strings; use `b64ToBytes`.

export type SessionId = number;
export type JobId = number;
export type RunId = number;
/** Microseconds since UNIX epoch. */
export type Timestamp = number;

export type Direction = "tx" | "rx";

export interface Frame {
  session: SessionId;
  seq: number;
  ts: Timestamp;
  dir: Direction;
  /** base64 */
  data: string;
  peer?: string;
}

export type Parity = "none" | "odd" | "even";
export type FlowControl = "none" | "software" | "hardware";

export interface SerialConfig {
  port: string;
  baud: number;
  dataBits?: number;
  parity?: Parity;
  stopBits?: number;
  flow?: FlowControl;
  dtr?: boolean | null;
  rts?: boolean | null;
}
export interface TcpClientConfig {
  host: string;
  port: number;
  autoReconnect?: boolean;
  reconnectIntervalMs?: number;
  connectTimeoutMs?: number;
}
export interface TcpServerConfig {
  bind: string;
  port: number;
  maxClients?: number;
}
export interface UdpConfig {
  bind: string;
  localPort: number;
  remoteHost?: string | null;
  remotePort?: number | null;
  broadcast?: boolean;
}

export type TransportConfig =
  | ({ type: "serial" } & SerialConfig)
  | ({ type: "tcpClient" } & TcpClientConfig)
  | ({ type: "tcpServer" } & TcpServerConfig)
  | ({ type: "udp" } & UdpConfig)
  | ({ type: "serialProxy" } & SerialProxyConfig)
  | ({ type: "serialTap" } & SerialTapConfig)
  | ({ type: "serialShare" } & SerialShareConfig)
  | ({ type: "virtualShare" } & VirtualShareConfig);

/** Network side of a port share. */
export type ShareNet =
  | { mode: "tcpServer"; bind?: string; port: number; maxClients?: number }
  | { mode: "tcpClient"; host: string; port: number; reconnectIntervalMs?: number };

/**
 * Port sharing, COM → network (like ser2net). Raw forwarding both ways. Frames are RX with
 * `peer` = sender (`localName` for the serial side, "ip:port" for network peers); injected
 * bytes are TX with `peer` = target. `SessionInfo.peers` = [localName, ...network peers].
 */
export interface SerialShareConfig {
  device: SerialConfig;
  net: ShareNet;
  /** RFC 2217: network peers may change baud/format/DTR/RTS. Default false (raw TCP). */
  rfc2217?: boolean;
  localName?: string;
}

/**
 * Port sharing, network → virtual COM: a virtual port (PTY on macOS/Linux, default
 * /tmp/portlab-net-<host>-<port>; com0com partner on Windows) connected to `net`.
 */
export interface VirtualShareConfig {
  virtualPort?: string | null;
  /** Initial line settings shown to the program (`port` unused). */
  line?: SerialConfig;
  net: ShareNet;
  /** RFC 2217 client: forward the program's line settings to the remote. */
  rfc2217?: boolean;
  localName?: string;
}

/** A session PortLab opens by itself on start. */
export interface StartupSession {
  id: string;
  config: SessionConfig;
  enabled?: boolean;
}

/**
 * Monitor (man-in-the-middle): program ⇄ virtual port ⇄ PortLab ⇄ real port ⇄ device.
 * Frames are RX with `peer` = name of the sending side; injected bytes are TX with
 * `peer` = target side. `SessionInfo.peers` = [appName, deviceName].
 */
export interface SerialProxyConfig {
  device: SerialConfig;
  /** macOS/Linux: symlink path PortLab creates (default /tmp/portlab-<port>); after open,
   *  holds the actual path. Windows: com0com partner port PortLab opens (required). */
  virtualPort?: string | null;
  appName?: string;
  deviceName?: string;
  /** Follow the program's baud/format (macOS/Linux) and DTR/RTS (com0com). Default true. */
  mirror?: boolean;
}

/** Monitor (passive hardware tap): adapter a hears A→B, adapter b hears B→A. Read-only. */
export interface SerialTapConfig {
  a: SerialConfig;
  b: SerialConfig;
  aName?: string;
  bName?: string;
}

export type TransportType = TransportConfig["type"];

export type Framing =
  | { mode: "none" }
  | { mode: "timeout"; ms: number }
  | { mode: "delimiter"; delimiter: number[]; include?: boolean; timeoutMs?: number | null }
  | { mode: "length"; len: number; timeoutMs?: number | null };

export interface SessionConfig {
  name?: string | null;
  transport: TransportConfig;
  framing?: Framing;
}

export type SessionState = "connecting" | "connected" | "reconnecting" | "closed" | "error";

export interface Stats {
  txBytes: number;
  rxBytes: number;
  txFrames: number;
  rxFrames: number;
  errors: number;
  txRate: number;
  rxRate: number;
}

export interface ModemSignals {
  cts: boolean;
  dsr: boolean;
  cd: boolean;
  ri: boolean;
}

export interface SessionInfo {
  id: SessionId;
  name: string;
  config: SessionConfig;
  state: SessionState;
  stats: Stats;
  peers: string[];
  /** Linked StartupSession id (opened automatically on start). */
  startupId?: string | null;
}

export type DataFormat = "ascii" | "hex" | "escaped";
export type Checksum = "none" | "crc16Modbus" | "crc16Ccitt" | "crc32" | "xor8" | "sum8" | "lrc";
export type LineEnding = "none" | "cr" | "lf" | "crlf";
export type Target = { kind: "all" } | { kind: "peer"; addr: string };

export interface Payload {
  data: string;
  format?: DataFormat;
  checksum?: Checksum;
  lineEnding?: LineEnding;
}

export interface SendRequest {
  session: SessionId;
  payload: Payload;
  target?: Target;
}
export interface RepeatRequest {
  send: SendRequest;
  intervalMs: number;
  count?: number | null;
}
export interface SendFileRequest {
  session: SessionId;
  path: string;
  chunkSize?: number;
  delayMs?: number;
  target?: Target;
}

export type MatchKind = "text" | "regex" | "hex";

export interface LogFilter {
  pattern: string;
  kind?: MatchKind;
  dir?: Direction | null;
  caseSensitive?: boolean;
}
export interface LogQuery {
  session: SessionId;
  afterSeq?: number | null;
  beforeSeq?: number | null;
  limit: number;
  filter?: LogFilter | null;
}
export type LogFormat = "txt" | "csv" | "bin";

export type PortKind = "usb" | "pci" | "bluetooth" | "virtual" | "unknown";
export interface PortInfo {
  name: string;
  kind: PortKind;
  vid?: number | null;
  pid?: number | null;
  serialNumber?: string | null;
  manufacturer?: string | null;
  product?: string | null;
  friendlyName: string;
  chip?: string | null;
  /** Name the user gave this device ("Bench PLC"). */
  alias?: string | null;
  aliasNote?: string | null;
}

/** A user-chosen device name (see PortAlias in types.rs for the matching rules). */
export interface PortAlias {
  key: DeviceKey;
  name: string;
  note?: string | null;
  /** µs since epoch */
  updated: Timestamp;
}

export interface BaudDetectRequest {
  port: string;
  candidates?: number[] | null;
  probe?: Payload | null;
  listenMs?: number | null;
}
export interface BaudScore {
  baud: number;
  score: number;
  bytes: number;
}
export interface BaudDetectResult {
  baud: number | null;
  confidence: number;
  scores: BaudScore[];
}

export interface DeviceKey {
  vid: number | null;
  pid: number | null;
  serialNumber: string | null;
  port: string | null;
}

/** "text" = rendered like a terminal (default); the others are per-frame log rows. */
export type ViewMode = "text" | "ascii" | "hex" | "both";
export type TimestampMode = "absolute" | "delta" | "off";
export interface ViewSettings {
  mode?: ViewMode;
  timestamps?: TimestampMode;
  ansiColors?: boolean;
  showTx?: boolean | null;
}

export interface DeviceProfile {
  key: DeviceKey;
  serial: SerialConfig;
  framing: Framing;
  view?: ViewSettings;
  lastUsed: Timestamp;
}

export interface Macro {
  id: string;
  label: string;
  key?: string | null;
  payload: Payload;
  repeatMs?: number | null;
}

export type HighlightColor = "danger" | "warning" | "success" | "accent" | "purple" | "pink" | "teal";
export interface HighlightRule {
  id: string;
  pattern: string;
  kind?: MatchKind;
  color: HighlightColor;
  enabled?: boolean;
}

export interface AutoResponseRule {
  id: string;
  enabled?: boolean;
  name: string;
  session?: SessionId | null;
  pattern: string;
  kind?: MatchKind;
  response: Payload;
  delayMs?: number;
  useCaptures?: boolean;
}

export interface BridgeConfig {
  a: SessionId;
  b: SessionId;
  bidirectional?: boolean;
}
export interface BridgeInfo {
  id: JobId;
  config: BridgeConfig;
  bytesAToB: number;
  bytesBToA: number;
}

export interface WorkspaceSession {
  config: SessionConfig;
  device?: DeviceKey | null;
  view?: ViewSettings;
  autoConnect?: boolean;
}

export const WORKSPACE_SCHEMA = 1;

export interface Workspace {
  schema: number;
  name: string;
  description?: string | null;
  sessions: WorkspaceSession[];
  macros: Macro[];
  highlights: HighlightRule[];
  autoResponses: AutoResponseRule[];
  decoders: string[];
  /** Opaque dockview layout JSON (or null). */
  layout: unknown;
}

export interface TemplateInfo {
  id: string;
  name: string;
  description: string;
  source: string;
  workspace: Workspace;
}

export type Theme = "system" | "light" | "dark";
export type Language = "vi" | "en";

export interface AppSettings {
  theme: Theme;
  language: Language;
  maxLogFrames: number;
  defaultFraming: Framing;
  defaultView: ViewSettings;
  checkUpdates: boolean;
  fontSize: number;
  lastWorkspace?: string | null;
  /** Built-in MCP server for AI assistants (off by default). */
  mcpEnabled?: boolean;
  mcpPort?: number;
}

// ── MCP (AI control) ──

export interface McpClientSnippets {
  /** JSON for claude_desktop_config.json / Cursor mcp.json ("mcpServers" entry). */
  claudeDesktop: string;
  /** Shell command for Claude Code. */
  claudeCode: string;
  /** Streamable-HTTP connection for clients that support URL + header. */
  http: string;
}

export interface McpStatus {
  enabled: boolean;
  running: boolean;
  /** "http://127.0.0.1:47820/mcp" when running. */
  url: string | null;
  port: number;
  token: string;
  /** Active MCP sessions (connected AI clients). */
  clients: number;
  /** Bind/start error, e.g. port in use. */
  error: string | null;
  /** Absolute path of the PortLab executable (used as `<exe> mcp` stdio command). */
  exePath: string;
  snippets: McpClientSnippets;
}

/** Tauri event `mcp://activity`, one per tool call. */
export interface McpActivity {
  /** µs since epoch */
  ts: number;
  tool: string;
  ok: boolean;
  /** Session the call acted on / created, if any. */
  session?: number | null;
  /** One line, e.g. "send 6 B to #2" or the error message. */
  summary: string;
}

export interface DecoderInfo {
  id: string;
  name: string;
  description: string;
  source: string;
}
export interface DecodedField {
  name: string;
  value: string;
  start: number;
  end: number;
  ok?: boolean;
}
export interface Decoded {
  decoder: string;
  summary: string;
  valid: boolean;
  fields: DecodedField[];
}

export type LogLevel = "debug" | "info" | "warn" | "error";

export interface ScriptRequest {
  code: string;
  session?: SessionId | null;
  name?: string | null;
  timeoutMs?: number | null;
}
export interface ScriptResult {
  runId: RunId;
  ok: boolean;
  passed: number;
  failed: number;
  durationMs: number;
  error?: string | null;
}

export interface PluginInfo {
  id: string;
  name: string;
  version: string;
  description?: string | null;
  path: string;
  decoders: string[];
  templates: string[];
  scripts: string[];
  error?: string | null;
}

export type ErrorCode =
  | "portBusy"
  | "permissionDenied"
  | "notFound"
  | "disconnected"
  | "connectionRefused"
  | "timeout"
  | "addressInUse"
  | "hostUnreachable"
  | "invalidConfig"
  | "invalidInput"
  | "io"
  | "script"
  | "other";

/** Shape of every rejected command promise. */
export interface CoreError {
  code: ErrorCode;
  message: string;
}

export type CoreEvent =
  | ({ kind: "frame" } & Frame)
  | { kind: "state"; session: SessionId; state: SessionState; message?: string | null }
  | { kind: "error"; session?: SessionId | null; code: ErrorCode; message: string }
  | { kind: "peerConnected"; session: SessionId; peer: string }
  | { kind: "peerDisconnected"; session: SessionId; peer: string }
  | { kind: "signals"; session: SessionId; signals: ModemSignals }
  | { kind: "stats"; session: SessionId; stats: Stats }
  | { kind: "portAdded"; port: PortInfo }
  | { kind: "portRemoved"; name: string }
  | { kind: "repeatDone"; job: JobId }
  | { kind: "ruleFired"; ruleId: string; session: SessionId }
  | { kind: "scriptLog"; runId: RunId; level: LogLevel; message: string }
  | { kind: "scriptDone"; result: ScriptResult }
  | { kind: "notice"; session: SessionId; message: string }
  | { kind: "bridgeStopped"; id: JobId; reason: string };

export interface AppInfo {
  version: string;
  dataDir: string;
  os: string;
  arch: string;
}

// ── helpers ──

export function b64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function bytesToB64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(bytes[i]);
  return btoa(s);
}

export function isCoreError(e: unknown): e is CoreError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}
