//! Tool parameter types. Field docs become the JSON-schema descriptions the AI sees,
//! so keep them short and concrete.

use portlab_core as core;
use portlab_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ───────────────────────────── shared enums ─────────────────────────────

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FormatArg {
    /// UTF-8 text as given.
    #[default]
    Ascii,
    /// Hex bytes: "01 03 0A FF", "01030AFF" or "0x01,0x03".
    Hex,
    /// Text with escapes: \r \n \t \\ \0 \xNN \uNNNN.
    Escaped,
}

impl From<FormatArg> for core::DataFormat {
    fn from(v: FormatArg) -> Self {
        match v {
            FormatArg::Ascii => Self::Ascii,
            FormatArg::Hex => Self::Hex,
            FormatArg::Escaped => Self::Escaped,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumArg {
    #[default]
    None,
    /// CRC-16/MODBUS, appended low byte first.
    Crc16Modbus,
    /// CRC-16/CCITT-FALSE, appended big-endian.
    Crc16Ccitt,
    /// CRC-32 (IEEE), appended little-endian.
    Crc32,
    Xor8,
    Sum8,
    /// Modbus ASCII LRC.
    Lrc,
}

impl From<ChecksumArg> for core::Checksum {
    fn from(v: ChecksumArg) -> Self {
        match v {
            ChecksumArg::None => Self::None,
            ChecksumArg::Crc16Modbus => Self::Crc16Modbus,
            ChecksumArg::Crc16Ccitt => Self::Crc16Ccitt,
            ChecksumArg::Crc32 => Self::Crc32,
            ChecksumArg::Xor8 => Self::Xor8,
            ChecksumArg::Sum8 => Self::Sum8,
            ChecksumArg::Lrc => Self::Lrc,
        }
    }
}

impl From<core::Checksum> for ChecksumArg {
    fn from(v: core::Checksum) -> Self {
        match v {
            core::Checksum::None => Self::None,
            core::Checksum::Crc16Modbus => Self::Crc16Modbus,
            core::Checksum::Crc16Ccitt => Self::Crc16Ccitt,
            core::Checksum::Crc32 => Self::Crc32,
            core::Checksum::Xor8 => Self::Xor8,
            core::Checksum::Sum8 => Self::Sum8,
            core::Checksum::Lrc => Self::Lrc,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LineEndingArg {
    #[default]
    None,
    Cr,
    Lf,
    Crlf,
}

impl From<LineEndingArg> for core::LineEnding {
    fn from(v: LineEndingArg) -> Self {
        match v {
            LineEndingArg::None => Self::None,
            LineEndingArg::Cr => Self::Cr,
            LineEndingArg::Lf => Self::Lf,
            LineEndingArg::Crlf => Self::Crlf,
        }
    }
}

impl From<core::LineEnding> for LineEndingArg {
    fn from(v: core::LineEnding) -> Self {
        match v {
            core::LineEnding::None => Self::None,
            core::LineEnding::Cr => Self::Cr,
            core::LineEnding::Lf => Self::Lf,
            core::LineEnding::Crlf => Self::Crlf,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MatchKindArg {
    /// Case-insensitive substring of the text.
    #[default]
    Text,
    /// Rust regex syntax on the text.
    Regex,
    /// Byte sequence in hex, "??" = any byte (e.g. "01 03 ?? 0D").
    Hex,
}

impl From<MatchKindArg> for core::MatchKind {
    fn from(v: MatchKindArg) -> Self {
        match v {
            MatchKindArg::Text => Self::Text,
            MatchKindArg::Regex => Self::Regex,
            MatchKindArg::Hex => Self::Hex,
        }
    }
}

impl From<core::MatchKind> for MatchKindArg {
    fn from(v: core::MatchKind) -> Self {
        match v {
            core::MatchKind::Text => Self::Text,
            core::MatchKind::Regex => Self::Regex,
            core::MatchKind::Hex => Self::Hex,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DirArg {
    /// Sent by PortLab.
    Tx,
    /// Received from the device / peer.
    Rx,
}

impl From<DirArg> for core::Direction {
    fn from(v: DirArg) -> Self {
        match v {
            DirArg::Tx => Self::Tx,
            DirArg::Rx => Self::Rx,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EncodingArg {
    /// Lossy UTF-8 with non-printables escaped (\r \n \xNN).
    #[default]
    Text,
    /// "01 03 0A FF".
    Hex,
    Both,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParityArg {
    None,
    Odd,
    Even,
}

impl From<ParityArg> for core::Parity {
    fn from(v: ParityArg) -> Self {
        match v {
            ParityArg::None => Self::None,
            ParityArg::Odd => Self::Odd,
            ParityArg::Even => Self::Even,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FlowArg {
    None,
    /// XON/XOFF.
    Software,
    /// RTS/CTS.
    Hardware,
}

impl From<FlowArg> for core::FlowControl {
    fn from(v: FlowArg) -> Self {
        match v {
            FlowArg::None => Self::None,
            FlowArg::Software => Self::Software,
            FlowArg::Hardware => Self::Hardware,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogFormatArg {
    /// "2026-12-02 10:21:04.561 RX  text" lines.
    Txt,
    /// ts_iso,dir,peer,hex,ascii.
    Csv,
    /// Raw received bytes only.
    Bin,
}

impl From<LogFormatArg> for core::LogFormat {
    fn from(v: LogFormatArg) -> Self {
        match v {
            LogFormatArg::Txt => Self::Txt,
            LogFormatArg::Csv => Self::Csv,
            LogFormatArg::Bin => Self::Bin,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FramingMode {
    /// Every read chunk is a frame.
    None,
    /// A frame ends after `ms` of silence (default mode, 20 ms).
    Timeout,
    /// A frame ends at `delimiter` (e.g. "\n").
    Delimiter,
    /// Fixed `len`-byte frames.
    Length,
}

/// How received bytes are grouped into RX frames.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FramingArg {
    pub mode: FramingMode,
    /// timeout mode: silence in ms that ends a frame (default 20).
    #[serde(default)]
    pub ms: Option<u64>,
    /// delimiter mode: escaped text, e.g. "\n" or "\r\n" or "\x03".
    #[serde(default)]
    pub delimiter: Option<String>,
    /// delimiter mode: keep the delimiter in the frame (default true).
    #[serde(default)]
    pub include: Option<bool>,
    /// length mode: bytes per frame.
    #[serde(default)]
    pub len: Option<usize>,
    /// delimiter/length modes: also end a partial frame after this many ms of silence.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl FramingArg {
    pub fn to_core(&self) -> Result<core::Framing> {
        Ok(match self.mode {
            FramingMode::None => core::Framing::None,
            FramingMode::Timeout => core::Framing::Timeout {
                ms: self.ms.or(self.timeout_ms).unwrap_or(20).max(1),
            },
            FramingMode::Delimiter => {
                let d = self.delimiter.as_deref().unwrap_or("\\n");
                let delimiter = core::pipeline::unescape(d)?;
                if delimiter.is_empty() {
                    return Err(Error::invalid_input("delimiter cannot be empty"));
                }
                core::Framing::Delimiter {
                    delimiter,
                    include: self.include.unwrap_or(true),
                    timeout_ms: self.timeout_ms,
                }
            }
            FramingMode::Length => {
                let len = self
                    .len
                    .filter(|l| *l > 0)
                    .ok_or_else(|| Error::invalid_input("length framing needs len > 0"))?;
                core::Framing::Length {
                    len,
                    timeout_ms: self.timeout_ms,
                }
            }
        })
    }
}

/// Payload as used by auto-response rules.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct PayloadArg {
    pub data: String,
    #[serde(default)]
    pub format: FormatArg,
    #[serde(default)]
    pub checksum: ChecksumArg,
    #[serde(default)]
    pub line_ending: LineEndingArg,
}

impl From<PayloadArg> for core::Payload {
    fn from(p: PayloadArg) -> Self {
        Self {
            data: p.data,
            format: p.format.into(),
            checksum: p.checksum.into(),
            line_ending: p.line_ending.into(),
        }
    }
}

impl From<core::Payload> for PayloadArg {
    fn from(p: core::Payload) -> Self {
        Self {
            data: p.data,
            format: match p.format {
                core::DataFormat::Ascii => FormatArg::Ascii,
                core::DataFormat::Hex => FormatArg::Hex,
                core::DataFormat::Escaped => FormatArg::Escaped,
            },
            checksum: p.checksum.into(),
            line_ending: p.line_ending.into(),
        }
    }
}

// ───────────────────────────── tool params ─────────────────────────────

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionArg {
    /// Session id (from open_* or list_sessions).
    pub session: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetPortAliasArgs {
    /// Serial port name the device is on now, e.g. "COM3" or "/dev/cu.usbserial-0001".
    pub port: String,
    /// Name to remember for the device ("Bench PLC"). Empty or omitted removes the name.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional note shown with the name (where it is, what it does).
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DetectBaudArgs {
    /// Serial port name, e.g. "COM3" or "/dev/cu.usbserial-0001".
    pub port: String,
    /// Escaped text written at each rate to provoke a reply, e.g. "AT\r\n". Omit to only listen.
    #[serde(default)]
    pub probe: Option<String>,
    /// Baud rates to try (default: common rates, 115200 first).
    #[serde(default)]
    pub candidates: Option<Vec<u32>>,
    /// Listen time per rate in ms (default 400).
    #[serde(default)]
    pub listen_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AutoBaud {
    /// Detect the baud rate by listening (see detect_baud).
    Auto,
}

/// A baud rate, or "auto".
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum BaudArg {
    Rate(u32),
    Auto(AutoBaud),
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenSerialArgs {
    /// Serial port name from list_ports, e.g. "COM3" or "/dev/cu.usbserial-0001".
    pub port: String,
    /// Baud rate, or "auto" to detect it. Default: the device's saved profile, else 115200.
    #[serde(default)]
    pub baud: Option<BaudArg>,
    /// 5..8 (default 8).
    #[serde(default)]
    pub data_bits: Option<u8>,
    #[serde(default)]
    pub parity: Option<ParityArg>,
    /// 1 or 2 (default 1).
    #[serde(default)]
    pub stop_bits: Option<u8>,
    #[serde(default)]
    pub flow: Option<FlowArg>,
    /// Initial DTR level (default: driver default). Many dev boards reset when DTR/RTS toggle.
    #[serde(default)]
    pub dtr: Option<bool>,
    /// Initial RTS level (default: driver default).
    #[serde(default)]
    pub rts: Option<bool>,
    #[serde(default)]
    pub framing: Option<FramingArg>,
    /// Tab name shown in PortLab.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenSerialProxyArgs {
    /// The real serial port the device is on, e.g. "/dev/cu.usbserial-0001" or "COM3".
    pub device_port: String,
    /// Baud rate of the device (default: the device's saved profile, else 115200).
    #[serde(default)]
    pub baud: Option<u32>,
    /// 5..8 (default 8).
    #[serde(default)]
    pub data_bits: Option<u8>,
    #[serde(default)]
    pub parity: Option<ParityArg>,
    /// 1 or 2 (default 1).
    #[serde(default)]
    pub stop_bits: Option<u8>,
    #[serde(default)]
    pub flow: Option<FlowArg>,
    /// macOS/Linux: path of the virtual port PortLab creates for the program
    /// (default /tmp/portlab-<device>). Windows: PortLab's end of a com0com pair, e.g.
    /// "CNCB0" (required; the program opens the other end, e.g. "CNCA0").
    #[serde(default)]
    pub virtual_port: Option<String>,
    /// Name of the program side in frames (`peer`), default "App".
    #[serde(default)]
    pub app_name: Option<String>,
    /// Name of the device side in frames (`peer`), default "Device".
    #[serde(default)]
    pub device_name: Option<String>,
    /// Apply line settings the program sets (baud, parity…) to the device (default true).
    #[serde(default)]
    pub mirror: Option<bool>,
    /// Display framing per side (forwarding is never delayed by it).
    #[serde(default)]
    pub framing: Option<FramingArg>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ShareModeArg {
    /// PortLab listens for TCP clients (listen_port).
    Server,
    /// PortLab connects to host:remote_port and reconnects automatically.
    Client,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShareSerialPortArgs {
    /// The serial port to share, e.g. "/dev/ttyUSB0" or "COM3".
    pub port: String,
    /// Baud rate of the device (default: the device's saved profile, else 115200).
    #[serde(default)]
    pub baud: Option<u32>,
    /// 5..8 (default 8).
    #[serde(default)]
    pub data_bits: Option<u8>,
    #[serde(default)]
    pub parity: Option<ParityArg>,
    /// 1 or 2 (default 1).
    #[serde(default)]
    pub stop_bits: Option<u8>,
    #[serde(default)]
    pub flow: Option<FlowArg>,
    /// "server" (other computers connect to PortLab) or "client" (PortLab connects out).
    pub mode: ShareModeArg,
    /// Server: TCP port to listen on (0 or omitted = any free port; the result says which).
    #[serde(default)]
    pub listen_port: Option<u16>,
    /// Server: address to listen on (default "0.0.0.0" = every network interface).
    #[serde(default)]
    pub bind: Option<String>,
    /// Client: host to connect to.
    #[serde(default)]
    pub host: Option<String>,
    /// Client: TCP port to connect to.
    #[serde(default)]
    pub remote_port: Option<u16>,
    /// Speak RFC 2217 (Telnet COM-PORT-OPTION) so network clients can change baud, format
    /// and DTR/RTS (default false = plain raw TCP).
    #[serde(default)]
    pub rfc2217: Option<bool>,
    /// Also open this share automatically every time PortLab starts.
    #[serde(default)]
    pub auto_start: Option<bool>,
    /// Tab name shown in PortLab.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateVirtualPortArgs {
    /// "client" (connect to a device server at host:remote_port) or "server" (wait for a
    /// device server to connect to listen_port).
    pub mode: ShareModeArg,
    /// Client: host of the device server.
    #[serde(default)]
    pub host: Option<String>,
    /// Client: TCP port of the device server.
    #[serde(default)]
    pub remote_port: Option<u16>,
    /// Server: TCP port to listen on (0 or omitted = any free port).
    #[serde(default)]
    pub listen_port: Option<u16>,
    /// macOS/Linux: path of the virtual port (default /tmp/portlab-net-<host>-<port>).
    /// Windows: PortLab's end of a com0com pair, e.g. "CNCB0" (required; programs open the
    /// other end, e.g. "CNCA0").
    #[serde(default)]
    pub virtual_port: Option<String>,
    /// Baud rate the virtual port starts with (default 115200).
    #[serde(default)]
    pub baud: Option<u32>,
    /// RFC 2217 client: line settings the program sets on the virtual port are applied to
    /// the remote serial port (default false = plain raw TCP).
    #[serde(default)]
    pub rfc2217: Option<bool>,
    /// Also create this virtual port automatically every time PortLab starts.
    #[serde(default)]
    pub auto_start: Option<bool>,
    /// Tab name shown in PortLab.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartupIdArg {
    /// Startup session id (from list_startup_sessions).
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenSerialTapArgs {
    /// Adapter listening to what side A transmits.
    pub a_port: String,
    /// Adapter listening to what side B transmits.
    pub b_port: String,
    /// Baud rate of the link (default 115200).
    #[serde(default)]
    pub baud: Option<u32>,
    /// 5..8 (default 8).
    #[serde(default)]
    pub data_bits: Option<u8>,
    #[serde(default)]
    pub parity: Option<ParityArg>,
    /// 1 or 2 (default 1).
    #[serde(default)]
    pub stop_bits: Option<u8>,
    /// Name of side A in frames (`peer`), default "A".
    #[serde(default)]
    pub a_name: Option<String>,
    /// Name of side B in frames (`peer`), default "B".
    #[serde(default)]
    pub b_name: Option<String>,
    #[serde(default)]
    pub framing: Option<FramingArg>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenTcpClientArgs {
    /// Host name or IP address.
    pub host: String,
    pub port: u16,
    /// Reconnect automatically when the connection drops (default true).
    #[serde(default)]
    pub auto_reconnect: Option<bool>,
    /// Connect timeout in ms (default 5000).
    #[serde(default)]
    pub connect_timeout_ms: Option<u64>,
    #[serde(default)]
    pub framing: Option<FramingArg>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenTcpServerArgs {
    /// Port to listen on (0 = any free port; the chosen port is returned).
    pub port: u16,
    /// Bind address (default "0.0.0.0" = all interfaces; "127.0.0.1" = this computer only).
    #[serde(default)]
    pub bind: Option<String>,
    /// Maximum simultaneous clients (default 64).
    #[serde(default)]
    pub max_clients: Option<u32>,
    #[serde(default)]
    pub framing: Option<FramingArg>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenUdpArgs {
    /// Local port (0 = any free port).
    pub local_port: u16,
    /// Bind address (default "0.0.0.0").
    #[serde(default)]
    pub bind: Option<String>,
    /// Default destination host for send.
    #[serde(default)]
    pub remote_host: Option<String>,
    /// Default destination port for send.
    #[serde(default)]
    pub remote_port: Option<u16>,
    /// Allow sending to broadcast addresses.
    #[serde(default)]
    pub broadcast: Option<bool>,
    #[serde(default)]
    pub framing: Option<FramingArg>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenameArgs {
    pub session: u32,
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetFramingArgs {
    pub session: u32,
    pub framing: FramingArg,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SendArgs {
    pub session: u32,
    /// Data to send, interpreted per `format`.
    pub data: String,
    /// ascii (default), hex ("01 03 0A FF") or escaped ("AT\r\n").
    #[serde(default)]
    pub format: Option<FormatArg>,
    /// Checksum appended after the data (before the line ending).
    #[serde(default)]
    pub checksum: Option<ChecksumArg>,
    /// Line ending appended last (default none). Most text consoles want "crlf" or "lf".
    #[serde(default)]
    pub line_ending: Option<LineEndingArg>,
    /// TCP server / UDP: send to this peer "ip:port" instead of all / the default remote.
    /// Serial proxy: inject into this side ("App" = to the program, "Device" = to the
    /// device; default the device).
    #[serde(default)]
    pub peer: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SendAndWaitArgs {
    pub session: u32,
    /// Data to send, interpreted per `format`.
    pub data: String,
    /// ascii (default), hex or escaped.
    #[serde(default)]
    pub format: Option<FormatArg>,
    #[serde(default)]
    pub checksum: Option<ChecksumArg>,
    /// Line ending appended last (default none). Most text consoles want "crlf" or "lf".
    #[serde(default)]
    pub line_ending: Option<LineEndingArg>,
    /// TCP server / UDP: send to and listen for this peer "ip:port". Serial proxy: inject
    /// into this side ("App" or "Device") and wait for that side's reply.
    #[serde(default)]
    pub peer: Option<String>,
    /// Stop as soon as the received data matches this pattern (e.g. "OK" or "\\d+\\.\\d+").
    /// Without it, stop after `idle_ms` of silence following the first reply.
    #[serde(default)]
    pub expect: Option<String>,
    /// How `expect` is matched (default text).
    #[serde(default)]
    pub kind: Option<MatchKindArg>,
    /// Give up after this many ms (default 2000, max 120000).
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Without `expect`: silence in ms that ends the reply (default 150).
    #[serde(default)]
    pub idle_ms: Option<u64>,
    /// Encoding of returned frames (default text).
    #[serde(default)]
    pub encoding: Option<EncodingArg>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadArgs {
    pub session: u32,
    /// Cursor: return frames with seq > after_seq, oldest first. Use `next_cursor` from the previous call.
    #[serde(default)]
    pub after_seq: Option<u64>,
    /// Without after_seq: return the last N frames (default 50).
    #[serde(default)]
    pub last: Option<usize>,
    /// Only frames in this direction.
    #[serde(default)]
    pub dir: Option<DirArg>,
    /// Only frames matching this pattern.
    #[serde(default)]
    pub filter: Option<String>,
    /// How `filter` is matched (default text).
    #[serde(default)]
    pub kind: Option<MatchKindArg>,
    /// text (default), hex or both.
    #[serde(default)]
    pub encoding: Option<EncodingArg>,
    /// Max frames to return with after_seq (default 200, max 5000).
    #[serde(default)]
    pub max_frames: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitForArgs {
    pub session: u32,
    /// Pattern to wait for in received data.
    pub pattern: String,
    /// text (default), regex or hex.
    #[serde(default)]
    pub kind: Option<MatchKindArg>,
    /// Give up after this many ms (default 5000, max 300000).
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Also search frames already logged after this seq (avoids missing a reply that came early).
    #[serde(default)]
    pub after_seq: Option<u64>,
    /// Direction to watch (default rx).
    #[serde(default)]
    pub dir: Option<DirArg>,
    #[serde(default)]
    pub encoding: Option<EncodingArg>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SignalsArgs {
    pub session: u32,
    /// Set DTR high (true) or low (false); omit to leave unchanged.
    #[serde(default)]
    pub dtr: Option<bool>,
    /// Set RTS high (true) or low (false); omit to leave unchanged.
    #[serde(default)]
    pub rts: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BreakArgs {
    pub session: u32,
    /// Break duration in ms (default 250).
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartRepeatArgs {
    pub session: u32,
    pub data: String,
    #[serde(default)]
    pub format: Option<FormatArg>,
    #[serde(default)]
    pub checksum: Option<ChecksumArg>,
    #[serde(default)]
    pub line_ending: Option<LineEndingArg>,
    #[serde(default)]
    pub peer: Option<String>,
    /// Interval between sends in ms (>= 1).
    pub interval_ms: u64,
    /// Number of sends; omit to repeat until stop_repeat.
    #[serde(default)]
    pub count: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct JobArg {
    /// Job id returned by start_repeat / send_file.
    pub job: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SendFileArgs {
    pub session: u32,
    /// Absolute path of the file to send.
    pub path: String,
    /// Bytes per chunk (default 256).
    #[serde(default)]
    pub chunk_size: Option<usize>,
    /// Pause between chunks in ms (default 0).
    #[serde(default)]
    pub delay_ms: Option<u64>,
    #[serde(default)]
    pub peer: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportLogArgs {
    pub session: u32,
    /// Absolute path of the file to write (overwritten).
    pub path: String,
    /// txt, csv or bin (default from the file extension, else txt).
    #[serde(default)]
    pub format: Option<LogFormatArg>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AutoRuleArg {
    /// Unique rule id (generated if omitted).
    #[serde(default)]
    pub id: Option<String>,
    /// Default true.
    #[serde(default)]
    pub enabled: Option<bool>,
    pub name: String,
    /// Restrict to one session; omit for every session.
    #[serde(default)]
    pub session: Option<u32>,
    /// Pattern matched against each received frame.
    pub pattern: String,
    #[serde(default)]
    pub kind: Option<MatchKindArg>,
    /// What to send back.
    pub response: PayloadArg,
    /// Delay before replying in ms.
    #[serde(default)]
    pub delay_ms: Option<u64>,
    /// Regex rules: allow $1 / ${name} capture references in response.data.
    #[serde(default)]
    pub use_captures: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetAutoResponsesArgs {
    /// The complete new rule list (replaces all rules; pass [] to remove all).
    pub rules: Vec<AutoRuleArg>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartBridgeArgs {
    /// First session id.
    pub a: u32,
    /// Second session id.
    pub b: u32,
    /// Forward both ways (default true); false = only a → b.
    #[serde(default)]
    pub bidirectional: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BridgeIdArg {
    /// Bridge id from start_bridge / list_bridges.
    pub id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunScriptArgs {
    /// JavaScript source using PortLab's scripting API (send, waitFor, sleep, log, test/assert…).
    pub code: String,
    /// Default session for send()/waitFor().
    #[serde(default)]
    pub session: Option<u32>,
    /// Display name, e.g. "check-version.js".
    #[serde(default)]
    pub name: Option<String>,
    /// Hard time limit in ms (default 60000 when wait=true, 10 minutes otherwise).
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Wait for the script to finish and return its log and result (default true).
    #[serde(default)]
    pub wait: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunIdArg {
    /// Run id returned by run_script.
    pub run_id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DecodeArgs {
    /// Decoder id from list_decoders, e.g. "modbus-rtu", "nmea".
    pub decoder: String,
    /// Bytes as hex.
    #[serde(default)]
    pub data_hex: Option<String>,
    /// Bytes as base64.
    #[serde(default)]
    pub data_base64: Option<String>,
    /// Decode a logged frame: session id (with seq).
    #[serde(default)]
    pub session: Option<u32>,
    /// Decode a logged frame: its seq.
    #[serde(default)]
    pub seq: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateSettingsArgs {
    /// Settings to change, same keys as get_settings (e.g. {"theme":"dark","maxLogFrames":200000}).
    /// MCP settings (mcpEnabled, mcpPort) cannot be changed by an AI.
    pub patch: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TemplateIdArg {
    /// Template id from list_templates.
    pub id: String,
}
