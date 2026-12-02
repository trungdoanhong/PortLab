//! Shared data contract for the whole app.
//!
//! Every type here is serialized to the frontend as JSON (camelCase fields,
//! tagged enums). `src/api/types.ts` mirrors this file 1:1 — change both together.

use serde::{Deserialize, Serialize};

pub type SessionId = u32;
pub type JobId = u32;
pub type RunId = u32;
/// Microseconds since UNIX epoch.
pub type Timestamp = u64;

pub fn now_us() -> Timestamp {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

/// Serialize `Vec<u8>` as a base64 string (compact over IPC and in JSON files).
pub mod b64 {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD
            .decode(s.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

// ───────────────────────────── Data frames ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Tx,
    Rx,
}

/// One logical chunk of data after framing (RX) or one send operation (TX).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub session: SessionId,
    /// Monotonic per session, starts at 1, shared by TX and RX.
    pub seq: u64,
    /// Timestamp of the first byte of the frame.
    pub ts: Timestamp,
    pub dir: Direction,
    #[serde(with = "b64")]
    pub data: Vec<u8>,
    /// Remote address "ip:port" for TCP server / UDP, None for serial & TCP client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
}

// ───────────────────────────── Session config ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Parity {
    #[default]
    None,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialConfig {
    /// OS port name: "COM3", "/dev/cu.usbserial-0001", "/dev/ttyUSB0".
    pub port: String,
    pub baud: u32,
    /// 5..=8
    #[serde(default = "default_data_bits")]
    pub data_bits: u8,
    #[serde(default)]
    pub parity: Parity,
    /// 1 or 2
    #[serde(default = "default_stop_bits")]
    pub stop_bits: u8,
    #[serde(default)]
    pub flow: FlowControl,
    /// Initial DTR/RTS level after open (None = leave driver default).
    #[serde(default)]
    pub dtr: Option<bool>,
    #[serde(default)]
    pub rts: Option<bool>,
}
fn default_data_bits() -> u8 {
    8
}
fn default_stop_bits() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpClientConfig {
    pub host: String,
    pub port: u16,
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    #[serde(default = "default_reconnect_ms")]
    pub reconnect_interval_ms: u64,
    #[serde(default = "default_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
}
fn default_true() -> bool {
    true
}
fn default_reconnect_ms() -> u64 {
    2000
}
fn default_connect_timeout_ms() -> u64 {
    5000
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpServerConfig {
    /// Bind address, e.g. "0.0.0.0" or "127.0.0.1".
    pub bind: String,
    pub port: u16,
    #[serde(default = "default_max_clients")]
    pub max_clients: u32,
}
fn default_max_clients() -> u32 {
    64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UdpConfig {
    pub bind: String,
    /// 0 = OS assigned.
    pub local_port: u16,
    /// Default destination for sends with Target::All.
    #[serde(default)]
    pub remote_host: Option<String>,
    #[serde(default)]
    pub remote_port: Option<u16>,
    #[serde(default)]
    pub broadcast: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TransportConfig {
    Serial(SerialConfig),
    TcpClient(TcpClientConfig),
    TcpServer(TcpServerConfig),
    Udp(UdpConfig),
    /// Monitor: PortLab sits between a program and a real serial port.
    SerialProxy(SerialProxyConfig),
    /// Monitor: two receive-only adapters tapped onto the two lines of a serial link.
    SerialTap(SerialTapConfig),
    /// Port sharing: a real serial port exposed on the network (like ser2net).
    SerialShare(SerialShareConfig),
    /// Port sharing: a virtual serial port backed by a network connection, so a
    /// program that only knows COM ports can reach a remote device.
    VirtualShare(VirtualShareConfig),
}

/// Network side of a port share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum ShareNet {
    /// Listen for clients. Local data goes to every client; data from any client goes to the local side.
    #[serde(rename_all = "camelCase")]
    TcpServer {
        #[serde(default = "default_bind_all")]
        bind: String,
        port: u16,
        #[serde(default = "default_share_clients")]
        max_clients: u32,
    },
    /// Connect to a remote server (serial device server, another PortLab…); reconnects automatically.
    #[serde(rename_all = "camelCase")]
    TcpClient {
        host: String,
        port: u16,
        #[serde(default = "default_reconnect_ms")]
        reconnect_interval_ms: u64,
    },
}
fn default_bind_all() -> String {
    "0.0.0.0".into()
}
fn default_share_clients() -> u32 {
    8
}

/// COM → network. Raw bytes are forwarded immediately both ways (framing only affects
/// display). Frames are RX with `peer` = the sender: `local_name` for the serial side,
/// "ip:port" for a network client/server. User-injected bytes are TX with `peer` = target
/// (`local_name`, a client address, or `Target::All` = every network peer).
/// `SessionInfo.peers` = [local_name, …connected network peers].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialShareConfig {
    pub device: SerialConfig,
    pub net: ShareNet,
    /// RFC 2217 (Telnet COM-PORT-OPTION): network peers may change baud, format, DTR/RTS
    /// and receive modem-line changes. Off = plain raw TCP.
    #[serde(default)]
    pub rfc2217: bool,
    #[serde(default = "default_local_name_device")]
    pub local_name: String,
}
fn default_local_name_device() -> String {
    "Device".into()
}

/// Network → virtual COM. PortLab creates a virtual serial port (macOS/Linux: PTY +
/// symlink, default `/tmp/portlab-net-<host>-<port>`; Windows: the com0com partner given
/// in `virtual_port`, required) and connects it to `net`. Same frame/peer conventions as
/// [`SerialShareConfig`]; the local side name is `local_name` ("Program" by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualShareConfig {
    /// See [`SerialProxyConfig::virtual_port`]. After opening, holds the actual path.
    #[serde(default)]
    pub virtual_port: Option<String>,
    /// Initial line settings shown to the program (port name unused).
    #[serde(default = "default_virtual_line")]
    pub line: SerialConfig,
    pub net: ShareNet,
    /// RFC 2217 client: line settings the program sets on the virtual port (and its
    /// DTR/RTS where observable) are sent to the remote; Telnet framing is stripped.
    #[serde(default)]
    pub rfc2217: bool,
    #[serde(default = "default_local_name_program")]
    pub local_name: String,
}
fn default_local_name_program() -> String {
    "Program".into()
}
fn default_virtual_line() -> SerialConfig {
    SerialConfig {
        port: String::new(),
        baud: 115_200,
        data_bits: 8,
        parity: Parity::None,
        stop_bits: 1,
        flow: FlowControl::None,
        dtr: None,
        rts: None,
    }
}

/// A session PortLab opens by itself when it starts (shares, monitors, any session).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupSession {
    /// Stable id (UUID-like string chosen by the UI).
    pub id: String,
    pub config: SessionConfig,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Man-in-the-middle serial monitor:
///
/// ```text
/// program ──► virtual port ◄──► PortLab ◄──► real port (`device`) ──► device
/// ```
///
/// Bytes are forwarded raw and immediately in both directions (framing only affects
/// how frames are displayed). Every chunk is recorded as an RX `Frame` whose `peer` is
/// the name of the side that SENT it (`app_name` or `device_name`). Bytes injected by
/// the user are TX frames whose `peer` is the side they were sent to
/// (`Target::Peer { addr: <side name> }`; `Target::All` = device side).
/// `SessionInfo.peers` = `[app_name, device_name]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialProxyConfig {
    /// The real port and its settings.
    pub device: SerialConfig,
    /// macOS/Linux: path of the symlink PortLab creates to its own virtual port
    /// (PTY); None = `/tmp/portlab-<basename of device.port>`. After opening, the
    /// session config holds the actual path the program must open.
    /// Windows: name of the com0com partner port PortLab opens (e.g. "CNCB0");
    /// the program opens the other end of the pair. Required on Windows.
    #[serde(default)]
    pub virtual_port: Option<String>,
    #[serde(default = "default_app_name")]
    pub app_name: String,
    #[serde(default = "default_device_name")]
    pub device_name: String,
    /// Follow line-setting changes the program makes on the virtual port (baud,
    /// data bits, parity, stop bits — macOS/Linux) and its DTR/RTS (com0com,
    /// seen as DSR/CTS on the partner port). Changes are reported as `Event::Notice`.
    #[serde(default = "default_true")]
    pub mirror: bool,
}
fn default_app_name() -> String {
    "App".into()
}
fn default_device_name() -> String {
    "Device".into()
}

/// Passive hardware tap: adapter `a` listens to the line A transmits on (A→B),
/// adapter `b` to the line B transmits on (B→A). Read-only: `send` is rejected.
/// Frames are RX with `peer` = the sending side's name. `SessionInfo.peers` = `[a_name, b_name]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialTapConfig {
    pub a: SerialConfig,
    pub b: SerialConfig,
    #[serde(default = "default_a_name")]
    pub a_name: String,
    #[serde(default = "default_b_name")]
    pub b_name: String,
}
fn default_a_name() -> String {
    "A".into()
}
fn default_b_name() -> String {
    "B".into()
}

/// How incoming bytes are grouped into RX frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Framing {
    /// Every read chunk becomes a frame.
    None,
    /// Flush when no byte has arrived for `ms` milliseconds.
    #[serde(rename_all = "camelCase")]
    Timeout { ms: u64 },
    /// Flush after `delimiter` is seen. Also flush after `timeout_ms` of silence if set.
    #[serde(rename_all = "camelCase")]
    Delimiter {
        delimiter: Vec<u8>,
        /// Keep the delimiter bytes in the frame data.
        #[serde(default = "default_true")]
        include: bool,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Fixed-length frames. Also flush partial frame after `timeout_ms` if set.
    #[serde(rename_all = "camelCase")]
    Length {
        len: usize,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
}

impl Default for Framing {
    fn default() -> Self {
        Framing::Timeout { ms: 20 }
    }
}

/// Hard cap: a frame never exceeds this many bytes; it is flushed early.
pub const MAX_FRAME_LEN: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfig {
    #[serde(default)]
    pub name: Option<String>,
    pub transport: TransportConfig,
    #[serde(default)]
    pub framing: Framing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Connecting,
    Connected,
    /// TCP client waiting to retry, or serial device unplugged and waiting for it to return.
    Reconnecting,
    Closed,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub tx_frames: u64,
    pub rx_frames: u64,
    pub errors: u64,
    /// Bytes/second averaged over the last ~1s.
    pub tx_rate: f64,
    pub rx_rate: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModemSignals {
    pub cts: bool,
    pub dsr: bool,
    pub cd: bool,
    pub ri: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: SessionId,
    pub name: String,
    pub config: SessionConfig,
    pub state: SessionState,
    pub stats: Stats,
    /// Connected peers (TCP server clients, UDP peers seen). Empty for serial/TCP client.
    pub peers: Vec<String>,
    /// Id of the [`StartupSession`] this session was opened from / is linked to.
    #[serde(default)]
    pub startup_id: Option<String>,
}

// ───────────────────────────── Sending ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DataFormat {
    /// UTF-8 text as typed.
    #[default]
    Ascii,
    /// "01 03 0A ff" / "01030AFF" / "0x01,0x03" — whitespace, commas and 0x prefixes ignored.
    Hex,
    /// Text with escapes: \r \n \t \\ \0 \xNN \uNNNN
    Escaped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Checksum {
    #[default]
    None,
    /// CRC-16/MODBUS, appended little-endian (low byte first).
    Crc16Modbus,
    /// CRC-16/CCITT-FALSE, appended big-endian.
    Crc16Ccitt,
    /// CRC-32 (IEEE), appended little-endian.
    Crc32,
    /// XOR of all bytes, 1 byte.
    Xor8,
    /// Sum of all bytes mod 256, 1 byte.
    Sum8,
    /// Modbus ASCII LRC (two's complement of sum), 1 byte.
    Lrc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    #[default]
    None,
    Cr,
    Lf,
    Crlf,
}

/// Who receives a send on multi-peer transports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    /// Serial / TCP client: the device. TCP server: every client. UDP: configured remote.
    #[default]
    All,
    Peer {
        addr: String,
    },
}

/// Payload + encoding options; reused by macros, auto-responses and repeat jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Payload {
    pub data: String,
    #[serde(default)]
    pub format: DataFormat,
    /// Checksum is computed over the encoded data and appended before the line ending.
    #[serde(default)]
    pub checksum: Checksum,
    #[serde(default)]
    pub line_ending: LineEnding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendRequest {
    pub session: SessionId,
    pub payload: Payload,
    #[serde(default)]
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatRequest {
    pub send: SendRequest,
    pub interval_ms: u64,
    /// None = until stopped.
    #[serde(default)]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendFileRequest {
    pub session: SessionId,
    pub path: String,
    #[serde(default = "default_chunk")]
    pub chunk_size: usize,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub target: Target,
}
fn default_chunk() -> usize {
    256
}

// ───────────────────────────── Logs ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    pub session: SessionId,
    /// Return frames with seq > after_seq.
    #[serde(default)]
    pub after_seq: Option<u64>,
    /// Return frames with seq < before_seq (for paging backwards).
    #[serde(default)]
    pub before_seq: Option<u64>,
    pub limit: usize,
    #[serde(default)]
    pub filter: Option<LogFilter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFilter {
    /// Text to look for. Interpreted per `kind`.
    pub pattern: String,
    #[serde(default)]
    pub kind: MatchKind,
    #[serde(default)]
    pub dir: Option<Direction>,
    #[serde(default)]
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    /// Substring of the frame decoded as lossy UTF-8.
    #[default]
    Text,
    Regex,
    /// Byte sequence, written in hex ("0D 0A"). "??" is a wildcard byte.
    Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// "2026-12-02 10:21:04.561 RX  AT version:2.4.0" (non-printables escaped)
    Txt,
    /// ts_iso,dir,peer,hex,ascii
    Csv,
    /// Raw RX bytes only, concatenated.
    Bin,
}

// ───────────────────────────── Devices ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortKind {
    Usb,
    Pci,
    Bluetooth,
    Virtual,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortInfo {
    pub name: String,
    pub kind: PortKind,
    #[serde(default)]
    pub vid: Option<u16>,
    #[serde(default)]
    pub pid: Option<u16>,
    #[serde(default)]
    pub serial_number: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub product: Option<String>,
    /// Human name: "ESP32 (CP2102)", "Arduino Uno", "USB Serial (CH340)", or the port name.
    pub friendly_name: String,
    /// Chip family if known: "CP210x", "CH340", "FTDI", "PL2303", "CDC-ACM"...
    #[serde(default)]
    pub chip: Option<String>,
    /// Name the user gave this device ("Bench PLC", "GPS on roof"), if any.
    #[serde(default)]
    pub alias: Option<String>,
    /// Optional free-text note stored with the alias.
    #[serde(default)]
    pub alias_note: Option<String>,
}

impl PortInfo {
    /// Key identifying the physical device behind this port.
    pub fn device_key(&self) -> DeviceKey {
        DeviceKey {
            vid: self.vid,
            pid: self.pid,
            serial_number: self.serial_number.clone(),
            port: Some(self.name.clone()),
        }
    }
}

/// A user-chosen name for a device, so it can be recognised next time.
///
/// Matching is strict (unlike device profiles) so a name never jumps to another
/// adapter of the same model: with a USB serial number → vid+pid+serial (any port);
/// vid+pid without serial (common for CH340) → vid+pid+port name; otherwise → port name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortAlias {
    pub key: DeviceKey,
    pub name: String,
    #[serde(default)]
    pub note: Option<String>,
    /// µs since epoch.
    pub updated: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaudDetectRequest {
    pub port: String,
    /// Defaults to [115200, 9600, 57600, 38400, 19200, 230400, 460800, 921600, 4800, 2400, 1200].
    #[serde(default)]
    pub candidates: Option<Vec<u32>>,
    /// Bytes to write after opening at each rate (e.g. "AT\r\n") to provoke a reply.
    #[serde(default)]
    pub probe: Option<Payload>,
    /// Listen time per candidate. Default 400.
    #[serde(default)]
    pub listen_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaudScore {
    pub baud: u32,
    /// 0.0..=1.0, share of "plausible text" in the received bytes.
    pub score: f32,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaudDetectResult {
    /// Best candidate, None if nothing was received at any rate.
    pub baud: Option<u32>,
    pub confidence: f32,
    pub scores: Vec<BaudScore>,
}

/// Identifies a physical device across reconnects / different COM numbers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceKey {
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub serial_number: Option<String>,
    /// Used when vid/pid are unknown.
    pub port: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    pub key: DeviceKey,
    pub serial: SerialConfig,
    pub framing: Framing,
    #[serde(default)]
    pub view: ViewSettings,
    /// Last used, us since epoch.
    pub last_used: Timestamp,
}

// ───────────────────────────── Workspace / settings ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    /// Rendered like a terminal screen: line breaks, CR overwrite, ANSI colors.
    #[default]
    Text,
    /// One log row per frame with escaped control characters.
    Ascii,
    Hex,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TimestampMode {
    #[default]
    Absolute,
    Delta,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ViewSettings {
    #[serde(default)]
    pub mode: ViewMode,
    #[serde(default)]
    pub timestamps: TimestampMode,
    #[serde(default = "default_true")]
    pub ansi_colors: bool,
    #[serde(default)]
    pub show_tx: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Macro {
    pub id: String,
    pub label: String,
    /// "F1".."F12" or None.
    #[serde(default)]
    pub key: Option<String>,
    pub payload: Payload,
    /// If set, clicking starts a repeat job with this interval.
    #[serde(default)]
    pub repeat_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightRule {
    pub id: String,
    pub pattern: String,
    #[serde(default)]
    pub kind: MatchKind,
    /// "danger" | "warning" | "success" | "accent" | "purple" | "pink" | "teal"
    pub color: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoResponseRule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub name: String,
    /// None = applies to every session.
    #[serde(default)]
    pub session: Option<SessionId>,
    pub pattern: String,
    #[serde(default)]
    pub kind: MatchKind,
    pub response: Payload,
    #[serde(default)]
    pub delay_ms: u64,
    /// Regex rules may reference capture groups in response.data as $1, $2, ${name}.
    #[serde(default)]
    pub use_captures: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConfig {
    pub a: SessionId,
    pub b: SessionId,
    /// false = only a -> b.
    #[serde(default = "default_true")]
    pub bidirectional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeInfo {
    pub id: JobId,
    pub config: BridgeConfig,
    pub bytes_a_to_b: u64,
    pub bytes_b_to_a: u64,
}

/// A session entry inside a saved workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSession {
    pub config: SessionConfig,
    /// For serial: prefer the port whose device matches this key (COM numbers change).
    #[serde(default)]
    pub device: Option<DeviceKey>,
    #[serde(default)]
    pub view: ViewSettings,
    /// Open automatically when the workspace loads.
    #[serde(default)]
    pub auto_connect: bool,
}

pub const WORKSPACE_SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub schema: u32,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub sessions: Vec<WorkspaceSession>,
    #[serde(default)]
    pub macros: Vec<Macro>,
    #[serde(default)]
    pub highlights: Vec<HighlightRule>,
    #[serde(default)]
    pub auto_responses: Vec<AutoResponseRule>,
    /// Ids of decoders to attach, e.g. "modbus-rtu".
    #[serde(default)]
    pub decoders: Vec<String>,
    /// Opaque panel layout owned by the frontend (dockview JSON).
    #[serde(default)]
    pub layout: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "builtin" or plugin id.
    pub source: String,
    pub workspace: Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub theme: Theme,
    /// "en" (default) | "vi"
    #[serde(default = "default_lang")]
    pub language: String,
    /// Frames kept in memory per session.
    #[serde(default = "default_max_frames")]
    pub max_log_frames: usize,
    #[serde(default)]
    pub default_framing: Framing,
    #[serde(default)]
    pub default_view: ViewSettings,
    #[serde(default = "default_true")]
    pub check_updates: bool,
    #[serde(default = "default_font_size")]
    pub font_size: u8,
    /// Last opened workspace file, restored on start.
    #[serde(default)]
    pub last_workspace: Option<String>,
    /// Let AI assistants control PortLab through the built-in MCP server
    /// (http://127.0.0.1:<mcp_port>/mcp, bearer token). Off by default.
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
}
pub const DEFAULT_MCP_PORT: u16 = 47820;
fn default_mcp_port() -> u16 {
    DEFAULT_MCP_PORT
}
fn default_lang() -> String {
    "en".into()
}
fn default_max_frames() -> usize {
    100_000
}
fn default_font_size() -> u8 {
    13
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            language: default_lang(),
            max_log_frames: default_max_frames(),
            default_framing: Framing::default(),
            default_view: ViewSettings {
                ansi_colors: true,
                ..Default::default()
            },
            check_updates: true,
            font_size: default_font_size(),
            last_workspace: None,
            mcp_enabled: false,
            mcp_port: DEFAULT_MCP_PORT,
        }
    }
}

// ───────────────────────────── Decoders / scripts / plugins ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecoderInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "builtin" or plugin id.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodedField {
    pub name: String,
    /// Human-readable value ("0x0003", "25.3", "Read Holding Registers").
    pub value: String,
    /// Byte range within the frame [start, end).
    pub start: usize,
    pub end: usize,
    /// false = this field failed validation (bad CRC, out of range...).
    #[serde(default = "default_true")]
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decoded {
    pub decoder: String,
    /// One-line summary: "Read Holding Registers #1 → 2 regs".
    pub summary: String,
    pub valid: bool,
    pub fields: Vec<DecodedField>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRequest {
    pub code: String,
    /// Default session for send()/waitFor() when the script does not pick one.
    #[serde(default)]
    pub session: Option<SessionId>,
    /// Display name ("test-modem.js").
    #[serde(default)]
    pub name: Option<String>,
    /// Hard limit; default 10 minutes.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptResult {
    pub run_id: RunId,
    pub ok: bool,
    pub passed: u32,
    pub failed: u32,
    pub duration_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    pub path: String,
    pub decoders: Vec<String>,
    pub templates: Vec<String>,
    pub scripts: Vec<String>,
    /// Load error, if the plugin could not be loaded.
    #[serde(default)]
    pub error: Option<String>,
}

// ───────────────────────────── Events (core → UI) ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// Port is open in another program.
    PortBusy,
    PermissionDenied,
    NotFound,
    /// Device unplugged / connection dropped.
    Disconnected,
    ConnectionRefused,
    Timeout,
    AddressInUse,
    HostUnreachable,
    InvalidConfig,
    /// Bad hex / escape in a payload.
    InvalidInput,
    Io,
    Script,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Frame(Frame),
    #[serde(rename_all = "camelCase")]
    State {
        session: SessionId,
        state: SessionState,
        #[serde(default)]
        message: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        #[serde(default)]
        session: Option<SessionId>,
        code: ErrorCode,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    PeerConnected {
        session: SessionId,
        peer: String,
    },
    #[serde(rename_all = "camelCase")]
    PeerDisconnected {
        session: SessionId,
        peer: String,
    },
    #[serde(rename_all = "camelCase")]
    Signals {
        session: SessionId,
        signals: ModemSignals,
    },
    /// Emitted ~1/s per open session.
    #[serde(rename_all = "camelCase")]
    Stats {
        session: SessionId,
        stats: Stats,
    },
    #[serde(rename_all = "camelCase")]
    PortAdded {
        port: PortInfo,
    },
    #[serde(rename_all = "camelCase")]
    PortRemoved {
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    RepeatDone {
        job: JobId,
    },
    #[serde(rename_all = "camelCase")]
    RuleFired {
        rule_id: String,
        session: SessionId,
    },
    #[serde(rename_all = "camelCase")]
    ScriptLog {
        run_id: RunId,
        level: LogLevel,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    ScriptDone {
        result: ScriptResult,
    },
    #[serde(rename_all = "camelCase")]
    Notice {
        session: SessionId,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    BridgeStopped {
        id: JobId,
        reason: String,
    },
}
