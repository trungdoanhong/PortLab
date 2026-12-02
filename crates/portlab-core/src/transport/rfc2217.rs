//! RFC 2217 — Telnet COM-PORT-OPTION, the protocol serial device servers (ser2net,
//! Moxa, Lantronix…) use to let a network client change a serial port's baud rate,
//! format and control lines.
//!
//! Everything here is pure protocol logic without I/O, so it is unit-tested byte by
//! byte; [`super::share`] wires it to sockets and ports:
//!
//! - [`Parser`]: splits a Telnet byte stream into data (IAC IAC unescaped) and
//!   commands / option negotiations / sub-negotiations, across chunk boundaries.
//! - [`escape`]: doubles 0xFF in outgoing data.
//! - [`Negotiator`]: option negotiation (BINARY, SUPPRESS-GO-AHEAD, COM-PORT-OPTION
//!   accepted, everything else refused) without the classic negotiation loops.
//! - Server role ([`handle_server_commands`]): applies SET-BAUDRATE / DATASIZE /
//!   PARITY / STOPSIZE / CONTROL / PURGE-DATA / masks to a [`ComPort`] and builds
//!   the replies (command + 100).
//! - Client role ([`client_line_commands`], [`set_control`]): the SET-* commands that
//!   describe a line-settings change.

use super::proxy::describe_line;
use crate::error::Result;
use crate::types::{FlowControl, ModemSignals, Parity, SerialConfig};

// ───────────────────────────── Telnet constants ─────────────────────────────

pub(crate) const IAC: u8 = 255;
pub(crate) const DONT: u8 = 254;
pub(crate) const DO: u8 = 253;
pub(crate) const WONT: u8 = 252;
pub(crate) const WILL: u8 = 251;
pub(crate) const SB: u8 = 250;
pub(crate) const SE: u8 = 240;

pub(crate) const OPT_BINARY: u8 = 0;
pub(crate) const OPT_SGA: u8 = 3;
pub(crate) const OPT_COM_PORT: u8 = 44;

/// COM-PORT-OPTION commands, client → server. Server replies use the code + 100.
pub(crate) mod cmd {
    pub const SIGNATURE: u8 = 0;
    pub const SET_BAUDRATE: u8 = 1;
    pub const SET_DATASIZE: u8 = 2;
    pub const SET_PARITY: u8 = 3;
    pub const SET_STOPSIZE: u8 = 4;
    pub const SET_CONTROL: u8 = 5;
    pub const NOTIFY_LINESTATE: u8 = 6;
    pub const NOTIFY_MODEMSTATE: u8 = 7;
    pub const FLOWCONTROL_SUSPEND: u8 = 8;
    pub const FLOWCONTROL_RESUME: u8 = 9;
    pub const SET_LINESTATE_MASK: u8 = 10;
    pub const SET_MODEMSTATE_MASK: u8 = 11;
    pub const PURGE_DATA: u8 = 12;
    /// Added to a command code in the server's replies / notifications.
    pub const SERVER: u8 = 100;
}

/// SET-CONTROL values.
pub(crate) mod control {
    pub const FLOW_REQUEST: u8 = 0;
    pub const FLOW_NONE: u8 = 1;
    pub const FLOW_XON: u8 = 2;
    pub const FLOW_HARDWARE: u8 = 3;
    pub const BREAK_REQUEST: u8 = 4;
    pub const BREAK_ON: u8 = 5;
    pub const BREAK_OFF: u8 = 6;
    pub const DTR_REQUEST: u8 = 7;
    pub const DTR_ON: u8 = 8;
    pub const DTR_OFF: u8 = 9;
    pub const RTS_REQUEST: u8 = 10;
    pub const RTS_ON: u8 = 11;
    pub const RTS_OFF: u8 = 12;
    pub const INBOUND_REQUEST: u8 = 13;
    pub const INBOUND_NONE: u8 = 14;
    pub const INBOUND_XON: u8 = 15;
    pub const INBOUND_HARDWARE: u8 = 16;
}

/// Longest sub-negotiation kept; longer ones are truncated (a hostile peer cannot
/// make us buffer without limit).
const MAX_SB: usize = 512;

/// Signature PortLab sends when asked.
pub(crate) fn signature() -> Vec<u8> {
    format!("PortLab {}", env!("CARGO_PKG_VERSION")).into_bytes()
}

// ───────────────────────────── escaping / encoding ─────────────────────────────

/// Data → Telnet: every 0xFF byte is doubled.
pub(crate) fn escape(data: &[u8]) -> Vec<u8> {
    let extra = data.iter().filter(|&&b| b == IAC).count();
    if extra == 0 {
        return data.to_vec();
    }
    let mut out = Vec::with_capacity(data.len() + extra);
    for &b in data {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out
}

/// `IAC <verb> <opt>`.
pub(crate) fn negotiate(verb: u8, opt: u8) -> [u8; 3] {
    [IAC, verb, opt]
}

/// `IAC SB <opt> <payload, IAC doubled> IAC SE`.
pub(crate) fn subnegotiation(opt: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 6);
    out.extend_from_slice(&[IAC, SB, opt]);
    out.extend_from_slice(&escape(payload));
    out.extend_from_slice(&[IAC, SE]);
    out
}

/// One COM-PORT-OPTION sub-negotiation: `IAC SB 44 <command> <value> IAC SE`.
pub(crate) fn com_port(command: u8, value: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(value.len() + 1);
    payload.push(command);
    payload.extend_from_slice(value);
    subnegotiation(OPT_COM_PORT, &payload)
}

// ───────────────────────────── parser ─────────────────────────────

/// One element of a Telnet stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    /// Plain data (IAC IAC already turned into one 0xFF). Consecutive data is merged.
    Data(Vec<u8>),
    /// WILL / WONT / DO / DONT for an option.
    Negotiate { verb: u8, opt: u8 },
    /// A complete sub-negotiation (`opt` and its unescaped payload).
    Sub { opt: u8, payload: Vec<u8> },
    /// Any other two-byte command (NOP, BRK, AYT…).
    Command(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Data,
    /// After IAC.
    Iac,
    /// After IAC WILL/WONT/DO/DONT: waiting for the option byte.
    Verb(u8),
    /// After IAC SB: waiting for the option byte.
    SbOpt,
    /// Inside a sub-negotiation.
    Sb,
    /// IAC inside a sub-negotiation.
    SbIac,
}

/// Incremental Telnet parser; state survives across [`Parser::feed`] calls, so an
/// IAC or a sub-negotiation split over two TCP segments is handled.
pub(crate) struct Parser {
    state: State,
    sb_opt: u8,
    sb: Vec<u8>,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    pub fn new() -> Self {
        Self {
            state: State::Data,
            sb_opt: 0,
            sb: Vec::new(),
        }
    }

    pub fn feed(&mut self, input: &[u8]) -> Vec<Item> {
        let mut out = Vec::new();
        let mut data: Vec<u8> = Vec::new();
        let flush = |data: &mut Vec<u8>, out: &mut Vec<Item>| {
            if !data.is_empty() {
                out.push(Item::Data(std::mem::take(data)));
            }
        };
        let mut i = 0;
        while i < input.len() {
            let b = input[i];
            match self.state {
                State::Data => {
                    // Fast path: copy everything up to the next IAC at once.
                    let end = input[i..]
                        .iter()
                        .position(|&x| x == IAC)
                        .map_or(input.len(), |p| i + p);
                    data.extend_from_slice(&input[i..end]);
                    if end < input.len() {
                        self.state = State::Iac;
                    }
                    i = end + 1;
                    continue;
                }
                State::Iac => match b {
                    IAC => {
                        data.push(IAC);
                        self.state = State::Data;
                    }
                    WILL | WONT | DO | DONT => self.state = State::Verb(b),
                    SB => self.state = State::SbOpt,
                    _ => {
                        flush(&mut data, &mut out);
                        out.push(Item::Command(b));
                        self.state = State::Data;
                    }
                },
                State::Verb(verb) => {
                    flush(&mut data, &mut out);
                    out.push(Item::Negotiate { verb, opt: b });
                    self.state = State::Data;
                }
                State::SbOpt => {
                    self.sb_opt = b;
                    self.sb.clear();
                    self.state = State::Sb;
                }
                State::Sb => {
                    if b == IAC {
                        self.state = State::SbIac;
                    } else if self.sb.len() < MAX_SB {
                        self.sb.push(b);
                    }
                }
                State::SbIac => match b {
                    IAC => {
                        if self.sb.len() < MAX_SB {
                            self.sb.push(IAC);
                        }
                        self.state = State::Sb;
                    }
                    SE => {
                        flush(&mut data, &mut out);
                        out.push(Item::Sub {
                            opt: self.sb_opt,
                            payload: std::mem::take(&mut self.sb),
                        });
                        self.state = State::Data;
                    }
                    _ => {
                        // Malformed (IAC <cmd> inside SB): end the sub-negotiation here
                        // and treat the byte as the command after an IAC.
                        flush(&mut data, &mut out);
                        out.push(Item::Sub {
                            opt: self.sb_opt,
                            payload: std::mem::take(&mut self.sb),
                        });
                        self.state = State::Iac;
                        continue; // re-dispatch `b` in the Iac state
                    }
                },
            }
            i += 1;
        }
        flush(&mut data, &mut out);
        out
    }
}

// ───────────────────────────── option negotiation ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Owns the serial port (SerialShare): accepts SET-* commands.
    Server,
    /// Owns the virtual port (VirtualShare): sends SET-* commands.
    Client,
}

/// Option state for both directions ("us" = options we perform, "them" = options
/// the peer performs). A reply is only sent when the state actually changes, and
/// never in answer to the acknowledgement of our own request, so two instances
/// can never loop.
pub(crate) struct Negotiator {
    role: Role,
    us: [bool; 256],
    them: [bool; 256],
    us_pending: [bool; 256],
    them_pending: [bool; 256],
}

fn supported(opt: u8) -> bool {
    matches!(opt, OPT_BINARY | OPT_SGA | OPT_COM_PORT)
}

impl Negotiator {
    pub fn new(role: Role) -> Self {
        Self {
            role,
            us: [false; 256],
            them: [false; 256],
            us_pending: [false; 256],
            them_pending: [false; 256],
        }
    }

    /// What to send right after connecting: binary both ways, no go-ahead, and the
    /// COM-PORT-OPTION request (server: DO, client: WILL).
    pub fn initial(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        for opt in [OPT_BINARY, OPT_SGA] {
            out.extend_from_slice(&self.request_us(opt));
            out.extend_from_slice(&self.request_them(opt));
        }
        match self.role {
            Role::Server => out.extend_from_slice(&self.request_them(OPT_COM_PORT)),
            Role::Client => out.extend_from_slice(&self.request_us(OPT_COM_PORT)),
        }
        out
    }

    fn request_us(&mut self, opt: u8) -> Vec<u8> {
        if self.us[opt as usize] || self.us_pending[opt as usize] {
            return Vec::new();
        }
        self.us_pending[opt as usize] = true;
        negotiate(WILL, opt).to_vec()
    }

    fn request_them(&mut self, opt: u8) -> Vec<u8> {
        if self.them[opt as usize] || self.them_pending[opt as usize] {
            return Vec::new();
        }
        self.them_pending[opt as usize] = true;
        negotiate(DO, opt).to_vec()
    }

    /// Handles a received WILL/WONT/DO/DONT; returns the reply bytes (maybe empty).
    pub fn handle(&mut self, verb: u8, opt: u8) -> Vec<u8> {
        let o = opt as usize;
        match verb {
            WILL => {
                if !supported(opt) {
                    self.them_pending[o] = false;
                    return negotiate(DONT, opt).to_vec();
                }
                let was_pending = std::mem::take(&mut self.them_pending[o]);
                if self.them[o] {
                    return Vec::new();
                }
                self.them[o] = true;
                if was_pending {
                    Vec::new()
                } else {
                    negotiate(DO, opt).to_vec()
                }
            }
            WONT => {
                let was_pending = std::mem::take(&mut self.them_pending[o]);
                if !self.them[o] {
                    return Vec::new(); // refusal of our DO, or already off
                }
                self.them[o] = false;
                if was_pending {
                    Vec::new()
                } else {
                    negotiate(DONT, opt).to_vec()
                }
            }
            DO => {
                if !supported(opt) {
                    self.us_pending[o] = false;
                    return negotiate(WONT, opt).to_vec();
                }
                let was_pending = std::mem::take(&mut self.us_pending[o]);
                if self.us[o] {
                    return Vec::new();
                }
                self.us[o] = true;
                if was_pending {
                    Vec::new()
                } else {
                    negotiate(WILL, opt).to_vec()
                }
            }
            DONT => {
                let was_pending = std::mem::take(&mut self.us_pending[o]);
                if !self.us[o] {
                    return Vec::new();
                }
                self.us[o] = false;
                if was_pending {
                    Vec::new()
                } else {
                    negotiate(WONT, opt).to_vec()
                }
            }
            _ => Vec::new(),
        }
    }

    /// True once COM-PORT-OPTION was agreed in either direction.
    pub fn com_port_active(&self) -> bool {
        self.us[OPT_COM_PORT as usize] || self.them[OPT_COM_PORT as usize]
    }

    #[cfg(test)]
    fn us(&self, opt: u8) -> bool {
        self.us[opt as usize]
    }

    #[cfg(test)]
    fn them(&self, opt: u8) -> bool {
        self.them[opt as usize]
    }
}

// ───────────────────────────── COM-PORT commands ─────────────────────────────

/// A decoded COM-PORT-OPTION sub-negotiation (command code without the +100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ComCmd {
    Signature(Vec<u8>),
    SetBaud(u32),
    SetDataSize(u8),
    SetParity(u8),
    SetStopSize(u8),
    SetControl(u8),
    NotifyLineState(u8),
    NotifyModemState(u8),
    FlowSuspend,
    FlowResume,
    LineStateMask(u8),
    ModemStateMask(u8),
    Purge(u8),
    Unknown(u8),
}

/// Decodes the payload of a COM-PORT-OPTION sub-negotiation.
/// Returns `(from_server, command)`; `from_server` = the code was ≥ 100.
pub(crate) fn parse_com(payload: &[u8]) -> Option<(bool, ComCmd)> {
    let (&code, value) = payload.split_first()?;
    let from_server = code >= cmd::SERVER;
    let base = if from_server {
        code - cmd::SERVER
    } else {
        code
    };
    let byte = || value.first().copied().unwrap_or(0);
    let c = match base {
        cmd::SIGNATURE => ComCmd::Signature(value.to_vec()),
        cmd::SET_BAUDRATE => {
            let mut b = [0u8; 4];
            let n = value.len().min(4);
            b[4 - n..].copy_from_slice(&value[..n]);
            ComCmd::SetBaud(u32::from_be_bytes(b))
        }
        cmd::SET_DATASIZE => ComCmd::SetDataSize(byte()),
        cmd::SET_PARITY => ComCmd::SetParity(byte()),
        cmd::SET_STOPSIZE => ComCmd::SetStopSize(byte()),
        cmd::SET_CONTROL => ComCmd::SetControl(byte()),
        cmd::NOTIFY_LINESTATE => ComCmd::NotifyLineState(byte()),
        cmd::NOTIFY_MODEMSTATE => ComCmd::NotifyModemState(byte()),
        cmd::FLOWCONTROL_SUSPEND => ComCmd::FlowSuspend,
        cmd::FLOWCONTROL_RESUME => ComCmd::FlowResume,
        cmd::SET_LINESTATE_MASK => ComCmd::LineStateMask(byte()),
        cmd::SET_MODEMSTATE_MASK => ComCmd::ModemStateMask(byte()),
        cmd::PURGE_DATA => ComCmd::Purge(byte()),
        other => ComCmd::Unknown(other),
    };
    Some((from_server, c))
}

fn parity_code(p: Parity) -> u8 {
    match p {
        Parity::None => 1,
        Parity::Odd => 2,
        Parity::Even => 3,
    }
}

fn flow_code(f: FlowControl) -> u8 {
    match f {
        FlowControl::None => control::FLOW_NONE,
        FlowControl::Software => control::FLOW_XON,
        FlowControl::Hardware => control::FLOW_HARDWARE,
    }
}

fn inbound_code(f: FlowControl) -> u8 {
    match f {
        FlowControl::None => control::INBOUND_NONE,
        FlowControl::Software => control::INBOUND_XON,
        FlowControl::Hardware => control::INBOUND_HARDWARE,
    }
}

/// `NOTIFY-MODEMSTATE` value: CD, RI, DSR, CTS in bits 7..4 and their changes
/// since `prev` in bits 3..0 (bit 2 = RI trailing edge).
pub(crate) fn modem_byte(now: ModemSignals, prev: Option<ModemSignals>) -> u8 {
    let mut v = 0u8;
    if now.cd {
        v |= 0x80;
    }
    if now.ri {
        v |= 0x40;
    }
    if now.dsr {
        v |= 0x20;
    }
    if now.cts {
        v |= 0x10;
    }
    if let Some(p) = prev {
        if p.cd != now.cd {
            v |= 0x08;
        }
        if p.ri && !now.ri {
            v |= 0x04;
        }
        if p.dsr != now.dsr {
            v |= 0x02;
        }
        if p.cts != now.cts {
            v |= 0x01;
        }
    }
    v
}

/// Modem lines from a `NOTIFY-MODEMSTATE` value.
pub(crate) fn modem_signals(v: u8) -> ModemSignals {
    ModemSignals {
        cd: v & 0x80 != 0,
        ri: v & 0x40 != 0,
        dsr: v & 0x20 != 0,
        cts: v & 0x10 != 0,
    }
}

// ───────────────────────────── server role ─────────────────────────────

/// What the server needs from the serial port it shares.
pub(crate) trait ComPort {
    /// Current line settings (port name included).
    fn line(&self) -> SerialConfig;
    fn set_line(&mut self, new: &SerialConfig) -> Result<()>;
    /// Current DTR / RTS levels (unknown = on: drivers raise both when opening).
    fn lines(&self) -> (bool, bool);
    fn set_dtr(&mut self, on: bool) -> Result<()>;
    fn set_rts(&mut self, on: bool) -> Result<()>;
    fn break_on(&self) -> bool;
    fn set_break(&mut self, on: bool) -> Result<()>;
    /// `rx` = data received from the device not yet sent; `tx` = data not yet transmitted.
    fn purge(&mut self, rx: bool, tx: bool) -> Result<()>;
    /// Current modem lines, if the port reports them.
    fn modem(&self) -> Option<ModemSignals>;
}

/// Per-client COM-PORT state kept by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerComState {
    pub modem_mask: u8,
    pub line_mask: u8,
    /// The client asked us to stop sending data (FLOWCONTROL-SUSPEND).
    pub suspended: bool,
}

impl Default for PeerComState {
    fn default() -> Self {
        // RFC 2217: the modem-state mask starts at 255, the line-state mask at 0.
        Self {
            modem_mask: 255,
            line_mask: 0,
            suspended: false,
        }
    }
}

/// Result of handling a batch of client commands.
#[derive(Debug, Default)]
pub(crate) struct ServerOutcome {
    /// Bytes to send back to the client (replies), already Telnet-encoded.
    pub reply: Vec<u8>,
    /// Human-readable changes ("192.168.1.20:51234 set 9600 8E1").
    pub notices: Vec<String>,
    /// New line settings if they changed.
    pub line_changed: Option<SerialConfig>,
}

fn reply(out: &mut Vec<u8>, command: u8, value: &[u8]) {
    out.extend_from_slice(&com_port(command + cmd::SERVER, value));
}

/// Applies the commands one client sent (in order) to `port` and builds the
/// replies. Line-setting commands of one batch are applied together, so a client
/// that sends baud + data size + parity + stop size at once produces one change
/// and one notice. `peer` names the client in notices.
pub(crate) fn handle_server_commands(
    port: &mut dyn ComPort,
    state: &mut PeerComState,
    peer: &str,
    cmds: &[ComCmd],
) -> ServerOutcome {
    let mut out = ServerOutcome::default();
    let current = port.line();
    let mut wanted = current.clone();
    // Line commands answered once the batch is applied: (command, was a query).
    let mut line_replies: Vec<u8> = Vec::new();
    let level = |on: bool| if on { "on" } else { "off" };
    let port_name = current.port.clone();
    let control_note = |out: &mut ServerOutcome, what: String, r: Result<()>| match r {
        Ok(()) => out.notices.push(format!("{peer} set {what}")),
        Err(e) => out.notices.push(format!(
            "{peer} set {what} — could not apply to {port_name}: {}",
            e.message
        )),
    };

    for c in cmds {
        match c {
            ComCmd::Signature(text) => {
                if text.is_empty() {
                    reply(&mut out.reply, cmd::SIGNATURE, &signature());
                } else {
                    tracing::debug!(%peer, signature = %String::from_utf8_lossy(text), "RFC 2217 client signature");
                }
            }
            ComCmd::SetBaud(b) => {
                if *b > 0 {
                    wanted.baud = *b;
                }
                line_replies.push(cmd::SET_BAUDRATE);
            }
            ComCmd::SetDataSize(d) => {
                if (5..=8).contains(d) {
                    wanted.data_bits = *d;
                }
                line_replies.push(cmd::SET_DATASIZE);
            }
            ComCmd::SetParity(p) => {
                match p {
                    1 => wanted.parity = Parity::None,
                    2 => wanted.parity = Parity::Odd,
                    3 => wanted.parity = Parity::Even,
                    _ => {} // query, MARK, SPACE (unsupported): report the current value
                }
                line_replies.push(cmd::SET_PARITY);
            }
            ComCmd::SetStopSize(s) => {
                if matches!(s, 1 | 2) {
                    wanted.stop_bits = *s;
                }
                line_replies.push(cmd::SET_STOPSIZE);
            }
            ComCmd::SetControl(v) => match *v {
                control::FLOW_REQUEST => line_replies.push(control::FLOW_REQUEST + 200),
                control::FLOW_NONE => {
                    wanted.flow = FlowControl::None;
                    line_replies.push(control::FLOW_REQUEST + 200);
                }
                control::FLOW_XON => {
                    wanted.flow = FlowControl::Software;
                    line_replies.push(control::FLOW_REQUEST + 200);
                }
                control::FLOW_HARDWARE => {
                    wanted.flow = FlowControl::Hardware;
                    line_replies.push(control::FLOW_REQUEST + 200);
                }
                control::INBOUND_REQUEST => line_replies.push(control::INBOUND_REQUEST + 200),
                control::INBOUND_NONE => {
                    wanted.flow = FlowControl::None;
                    line_replies.push(control::INBOUND_REQUEST + 200);
                }
                control::INBOUND_XON => {
                    wanted.flow = FlowControl::Software;
                    line_replies.push(control::INBOUND_REQUEST + 200);
                }
                control::INBOUND_HARDWARE => {
                    wanted.flow = FlowControl::Hardware;
                    line_replies.push(control::INBOUND_REQUEST + 200);
                }
                control::BREAK_REQUEST => {
                    let v = if port.break_on() {
                        control::BREAK_ON
                    } else {
                        control::BREAK_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                control::BREAK_ON | control::BREAK_OFF => {
                    let on = *v == control::BREAK_ON;
                    let r = port.set_break(on);
                    control_note(&mut out, format!("BREAK {}", level(on)), r);
                    let v = if port.break_on() {
                        control::BREAK_ON
                    } else {
                        control::BREAK_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                control::DTR_REQUEST => {
                    let v = if port.lines().0 {
                        control::DTR_ON
                    } else {
                        control::DTR_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                control::DTR_ON | control::DTR_OFF => {
                    let on = *v == control::DTR_ON;
                    let r = port.set_dtr(on);
                    control_note(&mut out, format!("DTR {}", level(on)), r);
                    let v = if port.lines().0 {
                        control::DTR_ON
                    } else {
                        control::DTR_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                control::RTS_REQUEST => {
                    let v = if port.lines().1 {
                        control::RTS_ON
                    } else {
                        control::RTS_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                control::RTS_ON | control::RTS_OFF => {
                    let on = *v == control::RTS_ON;
                    let r = port.set_rts(on);
                    control_note(&mut out, format!("RTS {}", level(on)), r);
                    let v = if port.lines().1 {
                        control::RTS_ON
                    } else {
                        control::RTS_OFF
                    };
                    reply(&mut out.reply, cmd::SET_CONTROL, &[v]);
                }
                other => {
                    // DCD / DTR / DSR flow control and unknown values: not supported;
                    // answer with the inbound flow setting so the client sees a refusal.
                    tracing::debug!(%peer, value = other, "RFC 2217: unsupported SET-CONTROL");
                    reply(
                        &mut out.reply,
                        cmd::SET_CONTROL,
                        &[inbound_code(current.flow)],
                    );
                }
            },
            ComCmd::NotifyModemState(_) => {
                // A client polling the modem lines: answer with their current state.
                let v = port.modem().map(|m| modem_byte(m, None)).unwrap_or(0);
                reply(
                    &mut out.reply,
                    cmd::NOTIFY_MODEMSTATE,
                    &[v & state.modem_mask],
                );
            }
            ComCmd::NotifyLineState(_) => {
                reply(&mut out.reply, cmd::NOTIFY_LINESTATE, &[0]);
            }
            ComCmd::FlowSuspend => state.suspended = true,
            ComCmd::FlowResume => state.suspended = false,
            ComCmd::LineStateMask(m) => {
                state.line_mask = *m;
                reply(&mut out.reply, cmd::SET_LINESTATE_MASK, &[*m]);
            }
            ComCmd::ModemStateMask(m) => {
                state.modem_mask = *m;
                reply(&mut out.reply, cmd::SET_MODEMSTATE_MASK, &[*m]);
            }
            ComCmd::Purge(v) => {
                let (rx, tx) = match v {
                    1 => (true, false),
                    2 => (false, true),
                    3 => (true, true),
                    _ => (false, false),
                };
                if rx || tx {
                    if let Err(e) = port.purge(rx, tx) {
                        tracing::debug!(%peer, "RFC 2217 purge failed: {e}");
                    }
                }
                reply(&mut out.reply, cmd::PURGE_DATA, &[*v]);
            }
            ComCmd::Unknown(code) => {
                tracing::debug!(%peer, code, "RFC 2217: unknown COM-PORT command ignored");
            }
        }
    }

    if wanted != current {
        let what = describe_line(&wanted);
        match port.set_line(&wanted) {
            Ok(()) => {
                out.notices.push(format!("{peer} set {what}"));
                out.line_changed = Some(port.line());
            }
            Err(e) => {
                // Best effort: go back to the settings that worked.
                let _ = port.set_line(&current);
                out.notices.push(format!(
                    "{peer} set {what} — could not apply to {port_name}: {}",
                    e.message
                ));
            }
        }
    }
    let now = port.line();
    for code in line_replies {
        match code {
            cmd::SET_BAUDRATE => reply(&mut out.reply, code, &now.baud.to_be_bytes()),
            cmd::SET_DATASIZE => reply(&mut out.reply, code, &[now.data_bits]),
            cmd::SET_PARITY => reply(&mut out.reply, code, &[parity_code(now.parity)]),
            cmd::SET_STOPSIZE => reply(&mut out.reply, code, &[now.stop_bits]),
            c if c == control::FLOW_REQUEST + 200 => {
                reply(&mut out.reply, cmd::SET_CONTROL, &[flow_code(now.flow)])
            }
            _ => reply(&mut out.reply, cmd::SET_CONTROL, &[inbound_code(now.flow)]),
        }
    }
    out
}

// ───────────────────────────── client role ─────────────────────────────

/// SET-* commands describing `new`: every field when `prev` is None (first sync
/// after connecting), otherwise only the fields that differ.
pub(crate) fn client_line_commands(prev: Option<&SerialConfig>, new: &SerialConfig) -> Vec<u8> {
    let mut out = Vec::new();
    let changed = |f: fn(&SerialConfig) -> u32| prev.is_none_or(|p| f(p) != f(new));
    if changed(|c| c.baud) && new.baud > 0 {
        out.extend_from_slice(&com_port(cmd::SET_BAUDRATE, &new.baud.to_be_bytes()));
    }
    if changed(|c| c.data_bits as u32) {
        out.extend_from_slice(&com_port(cmd::SET_DATASIZE, &[new.data_bits]));
    }
    if changed(|c| parity_code(c.parity) as u32) {
        out.extend_from_slice(&com_port(cmd::SET_PARITY, &[parity_code(new.parity)]));
    }
    if changed(|c| c.stop_bits as u32) {
        out.extend_from_slice(&com_port(cmd::SET_STOPSIZE, &[new.stop_bits]));
    }
    if changed(|c| flow_code(c.flow) as u32) {
        out.extend_from_slice(&com_port(cmd::SET_CONTROL, &[flow_code(new.flow)]));
    }
    out
}

/// `SET-CONTROL <value>`.
pub(crate) fn set_control(value: u8) -> Vec<u8> {
    com_port(cmd::SET_CONTROL, &[value])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    fn line() -> SerialConfig {
        SerialConfig {
            port: "/dev/fake".into(),
            baud: 115_200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: FlowControl::None,
            dtr: None,
            rts: None,
        }
    }

    #[derive(Default)]
    struct FakePort {
        cfg: Option<SerialConfig>,
        dtr: bool,
        rts: bool,
        brk: bool,
        purged: Vec<(bool, bool)>,
        refuse_baud: Option<u32>,
        modem: Option<ModemSignals>,
    }

    impl ComPort for FakePort {
        fn line(&self) -> SerialConfig {
            self.cfg.clone().unwrap_or_else(line)
        }
        fn set_line(&mut self, new: &SerialConfig) -> Result<()> {
            if Some(new.baud) == self.refuse_baud {
                return Err(Error::invalid_config("bad baud"));
            }
            self.cfg = Some(new.clone());
            Ok(())
        }
        fn lines(&self) -> (bool, bool) {
            (self.dtr, self.rts)
        }
        fn set_dtr(&mut self, on: bool) -> Result<()> {
            self.dtr = on;
            Ok(())
        }
        fn set_rts(&mut self, on: bool) -> Result<()> {
            self.rts = on;
            Ok(())
        }
        fn break_on(&self) -> bool {
            self.brk
        }
        fn set_break(&mut self, on: bool) -> Result<()> {
            self.brk = on;
            Ok(())
        }
        fn purge(&mut self, rx: bool, tx: bool) -> Result<()> {
            self.purged.push((rx, tx));
            Ok(())
        }
        fn modem(&self) -> Option<ModemSignals> {
            self.modem
        }
    }

    fn subs(items: &[Item]) -> Vec<ComCmd> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Sub { opt, payload } if *opt == OPT_COM_PORT => {
                    parse_com(payload).map(|(_, c)| c)
                }
                _ => None,
            })
            .collect()
    }

    fn data(items: &[Item]) -> Vec<u8> {
        items
            .iter()
            .flat_map(|i| match i {
                Item::Data(d) => d.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn escaping_round_trips_every_byte() {
        let all: Vec<u8> = (0..=255u8).chain([255, 255, 0, 255]).collect();
        let esc = escape(&all);
        assert_eq!(esc.len(), all.len() + 4);
        assert_eq!(escape(b"plain"), b"plain");
        assert_eq!(escape(&[1, 255, 2]), vec![1, 255, 255, 2]);
        let mut p = Parser::new();
        assert_eq!(p.feed(&esc), vec![Item::Data(all.clone())]);
        // Byte by byte: same result.
        let mut p = Parser::new();
        let mut got = Vec::new();
        for b in &esc {
            got.extend(data(&p.feed(std::slice::from_ref(b))));
        }
        assert_eq!(got, all);
    }

    #[test]
    fn parser_handles_commands_split_anywhere() {
        // data, IAC IAC, WILL COM-PORT, SB SET-BAUDRATE 9600 with an escaped 0xFF
        // inside a fake value, NOP, more data.
        let mut stream = b"ab".to_vec();
        stream.extend_from_slice(&[IAC, IAC]);
        stream.extend_from_slice(&[IAC, WILL, OPT_COM_PORT]);
        stream.extend_from_slice(&com_port(cmd::SET_BAUDRATE, &9600u32.to_be_bytes()));
        stream.extend_from_slice(&com_port(cmd::SET_LINESTATE_MASK, &[0xFF]));
        stream.extend_from_slice(&[IAC, 241]);
        stream.extend_from_slice(b"cd");
        let expected = vec![
            Item::Data(vec![b'a', b'b', 0xFF]),
            Item::Negotiate {
                verb: WILL,
                opt: OPT_COM_PORT,
            },
            Item::Sub {
                opt: OPT_COM_PORT,
                payload: vec![cmd::SET_BAUDRATE, 0, 0, 0x25, 0x80],
            },
            Item::Sub {
                opt: OPT_COM_PORT,
                payload: vec![cmd::SET_LINESTATE_MASK, 0xFF],
            },
            Item::Command(241),
            Item::Data(b"cd".to_vec()),
        ];
        let mut p = Parser::new();
        assert_eq!(p.feed(&stream), expected);
        // Every possible split point gives the same items (data may be split in two).
        for cut in 0..=stream.len() {
            let mut p = Parser::new();
            let mut items = p.feed(&stream[..cut]);
            items.extend(p.feed(&stream[cut..]));
            let mut merged: Vec<Item> = Vec::new();
            for it in items {
                match (merged.last_mut(), it) {
                    (Some(Item::Data(a)), Item::Data(b)) => a.extend(b),
                    (_, it) => merged.push(it),
                }
            }
            assert_eq!(merged, expected, "split at {cut}");
        }
    }

    #[test]
    fn parser_survives_malformed_and_oversized_subnegotiations() {
        let mut p = Parser::new();
        // IAC WILL inside an SB ends it.
        let items = p.feed(&[IAC, SB, OPT_COM_PORT, 1, 2, IAC, WILL, OPT_SGA, b'x']);
        assert_eq!(
            items,
            vec![
                Item::Sub {
                    opt: OPT_COM_PORT,
                    payload: vec![1, 2]
                },
                Item::Negotiate {
                    verb: WILL,
                    opt: OPT_SGA
                },
                Item::Data(b"x".to_vec())
            ]
        );
        let mut big = vec![IAC, SB, 99];
        big.extend(std::iter::repeat_n(7u8, 10_000));
        big.extend_from_slice(&[IAC, SE, b'y']);
        let items = p.feed(&big);
        match &items[0] {
            Item::Sub { opt: 99, payload } => assert_eq!(payload.len(), MAX_SB),
            other => panic!("{other:?}"),
        }
        assert_eq!(items[1], Item::Data(b"y".to_vec()));
    }

    #[test]
    fn com_commands_decode() {
        assert_eq!(
            parse_com(&[1, 0, 0, 0x25, 0x80]),
            Some((false, ComCmd::SetBaud(9600)))
        );
        assert_eq!(
            parse_com(&[101, 0, 1, 0xC2, 0x00]),
            Some((true, ComCmd::SetBaud(115_200)))
        );
        assert_eq!(parse_com(&[2, 7]), Some((false, ComCmd::SetDataSize(7))));
        assert_eq!(parse_com(&[3]), Some((false, ComCmd::SetParity(0))));
        assert_eq!(
            parse_com(&[107, 0x30]),
            Some((true, ComCmd::NotifyModemState(0x30)))
        );
        assert_eq!(parse_com(&[12, 3]), Some((false, ComCmd::Purge(3))));
        assert_eq!(parse_com(&[0]), Some((false, ComCmd::Signature(vec![]))));
        assert_eq!(parse_com(&[]), None);
        assert_eq!(parse_com(&[42]), Some((false, ComCmd::Unknown(42))));
    }

    #[test]
    fn negotiation_converges_and_refuses_unknown_options() {
        let mut server = Negotiator::new(Role::Server);
        let mut client = Negotiator::new(Role::Client);
        let mut to_client = server.initial();
        let mut to_server = client.initial();
        // Exchange until quiet; must converge quickly.
        for round in 0.. {
            assert!(round < 10, "negotiation loops");
            if to_client.is_empty() && to_server.is_empty() {
                break;
            }
            let mut next_to_server = Vec::new();
            for it in Parser::new().feed(&to_client) {
                if let Item::Negotiate { verb, opt } = it {
                    next_to_server.extend(client.handle(verb, opt));
                }
            }
            let mut next_to_client = Vec::new();
            for it in Parser::new().feed(&to_server) {
                if let Item::Negotiate { verb, opt } = it {
                    next_to_client.extend(server.handle(verb, opt));
                }
            }
            to_client = next_to_client;
            to_server = next_to_server;
        }
        assert!(server.com_port_active() && client.com_port_active());
        assert!(server.them(OPT_COM_PORT) && client.us(OPT_COM_PORT));
        for opt in [OPT_BINARY, OPT_SGA] {
            assert!(server.us(opt) && server.them(opt) && client.us(opt) && client.them(opt));
        }

        // Unknown options are refused; repeated requests do not create loops.
        let mut n = Negotiator::new(Role::Server);
        assert_eq!(n.handle(WILL, 1), negotiate(DONT, 1).to_vec()); // ECHO
        assert_eq!(n.handle(DO, 24), negotiate(WONT, 24).to_vec()); // TERMINAL-TYPE
        assert_eq!(n.handle(WONT, 1), Vec::<u8>::new());
        assert_eq!(n.handle(DONT, 24), Vec::<u8>::new());
        // Unsolicited WILL BINARY → DO; a repeat is ignored; WONT → DONT once.
        assert_eq!(
            n.handle(WILL, OPT_BINARY),
            negotiate(DO, OPT_BINARY).to_vec()
        );
        assert_eq!(n.handle(WILL, OPT_BINARY), Vec::<u8>::new());
        assert_eq!(
            n.handle(WONT, OPT_BINARY),
            negotiate(DONT, OPT_BINARY).to_vec()
        );
        assert_eq!(n.handle(WONT, OPT_BINARY), Vec::<u8>::new());
        // Our own request refused: no reply.
        let mut c = Negotiator::new(Role::Client);
        let init = c.initial();
        assert!(init.windows(3).any(|w| w == negotiate(WILL, OPT_COM_PORT)));
        assert_eq!(c.handle(DONT, OPT_COM_PORT), Vec::<u8>::new());
        assert!(!c.com_port_active());
    }

    #[test]
    fn server_applies_line_settings_in_one_batch() {
        let mut port = FakePort::default();
        let mut st = PeerComState::default();
        let cmds = vec![
            ComCmd::SetBaud(9600),
            ComCmd::SetDataSize(7),
            ComCmd::SetParity(3),
            ComCmd::SetStopSize(2),
        ];
        let out = handle_server_commands(&mut port, &mut st, "10.0.0.2:5000", &cmds);
        let cfg = port.line();
        assert_eq!(
            (cfg.baud, cfg.data_bits, cfg.parity, cfg.stop_bits),
            (9600, 7, Parity::Even, 2)
        );
        assert_eq!(out.notices.len(), 1);
        assert_eq!(out.notices[0], "10.0.0.2:5000 set 9600 7E2");
        assert_eq!(out.line_changed, Some(cfg));
        let mut expected = com_port(101, &9600u32.to_be_bytes());
        expected.extend(com_port(102, &[7]));
        expected.extend(com_port(103, &[3]));
        expected.extend(com_port(104, &[2]));
        assert_eq!(out.reply, expected);

        // Queries (value 0) only report; unsupported values report the current value.
        let out = handle_server_commands(
            &mut port,
            &mut st,
            "p",
            &[
                ComCmd::SetBaud(0),
                ComCmd::SetParity(4),
                ComCmd::SetDataSize(9),
                ComCmd::SetStopSize(3),
            ],
        );
        assert!(out.notices.is_empty() && out.line_changed.is_none());
        let mut expected = com_port(101, &9600u32.to_be_bytes());
        expected.extend(com_port(103, &[3]));
        expected.extend(com_port(102, &[7]));
        expected.extend(com_port(104, &[2]));
        assert_eq!(out.reply, expected);
    }

    #[test]
    fn server_reverts_refused_settings() {
        let mut port = FakePort {
            refuse_baud: Some(12345),
            ..Default::default()
        };
        let mut st = PeerComState::default();
        let out = handle_server_commands(&mut port, &mut st, "c", &[ComCmd::SetBaud(12345)]);
        assert_eq!(port.line().baud, 115_200);
        assert!(
            out.notices[0].contains("could not apply"),
            "{:?}",
            out.notices
        );
        assert_eq!(out.reply, com_port(101, &115_200u32.to_be_bytes()));
        assert!(out.line_changed.is_none());
    }

    #[test]
    fn server_control_lines_flow_purge_masks() {
        let mut port = FakePort {
            dtr: true,
            rts: true,
            modem: Some(ModemSignals {
                cts: true,
                dsr: false,
                cd: true,
                ri: false,
            }),
            ..Default::default()
        };
        let mut st = PeerComState::default();
        let cmds = [
            ComCmd::SetControl(control::DTR_OFF),
            ComCmd::SetControl(control::RTS_REQUEST),
            ComCmd::SetControl(control::BREAK_ON),
            ComCmd::SetControl(control::FLOW_HARDWARE),
            ComCmd::Purge(3),
            ComCmd::ModemStateMask(0xF0),
            ComCmd::NotifyModemState(0),
            ComCmd::FlowSuspend,
            ComCmd::Signature(vec![]),
        ];
        let out = handle_server_commands(&mut port, &mut st, "peer", &cmds);
        assert!(!port.dtr && port.rts && port.brk);
        assert_eq!(port.line().flow, FlowControl::Hardware);
        assert_eq!(port.purged, vec![(true, true)]);
        assert_eq!(st.modem_mask, 0xF0);
        assert!(st.suspended);
        let mut expected = Vec::new();
        expected.extend(set_reply(control::DTR_OFF));
        expected.extend(set_reply(control::RTS_ON));
        expected.extend(set_reply(control::BREAK_ON));
        expected.extend(com_port(112, &[3]));
        expected.extend(com_port(111, &[0xF0]));
        expected.extend(com_port(107, &[0x90]));
        expected.extend(com_port(100, &signature()));
        expected.extend(set_reply(control::FLOW_HARDWARE)); // line reply after apply
        assert_eq!(out.reply, expected);
        let n = out.notices.join("\n");
        assert!(n.contains("peer set DTR off"), "{n}");
        assert!(n.contains("peer set BREAK on"), "{n}");
        assert!(n.contains("RTS/CTS"), "{n}");
    }

    fn set_reply(v: u8) -> Vec<u8> {
        com_port(cmd::SET_CONTROL + cmd::SERVER, &[v])
    }

    #[test]
    fn modem_state_bits() {
        let a = ModemSignals {
            cts: true,
            dsr: true,
            cd: false,
            ri: true,
        };
        let b = ModemSignals {
            cts: false,
            dsr: true,
            cd: true,
            ri: false,
        };
        assert_eq!(modem_byte(a, None), 0x70);
        assert_eq!(modem_byte(b, Some(a)), 0x80 | 0x20 | 0x08 | 0x04 | 0x01);
        assert_eq!(modem_signals(0xB0), b.clone_with_cts(true));
    }

    impl ModemSignals {
        fn clone_with_cts(mut self, cts: bool) -> Self {
            self.cts = cts;
            self
        }
    }

    #[test]
    fn client_sends_only_changed_fields() {
        let a = line();
        let all = client_line_commands(None, &a);
        let cmds = subs(&Parser::new().feed(&all));
        assert_eq!(
            cmds,
            vec![
                ComCmd::SetBaud(115_200),
                ComCmd::SetDataSize(8),
                ComCmd::SetParity(1),
                ComCmd::SetStopSize(1),
                ComCmd::SetControl(control::FLOW_NONE),
            ]
        );
        let b = SerialConfig {
            baud: 9600,
            parity: Parity::Odd,
            ..a.clone()
        };
        let diff = client_line_commands(Some(&a), &b);
        assert_eq!(
            subs(&Parser::new().feed(&diff)),
            vec![ComCmd::SetBaud(9600), ComCmd::SetParity(2)]
        );
        assert!(client_line_commands(Some(&b), &b).is_empty());
        // A baud whose bytes contain 0xFF is escaped on the wire and decodes back.
        let odd = SerialConfig {
            baud: 0x00FF_FF01,
            ..a.clone()
        };
        let wire = client_line_commands(Some(&a), &odd);
        assert!(wire.windows(2).any(|w| w == [IAC, IAC]));
        assert_eq!(
            subs(&Parser::new().feed(&wire)),
            vec![ComCmd::SetBaud(0x00FF_FF01)]
        );
    }

    /// A client and a server talking through the parser: the client's change
    /// reaches the server's port, the replies are understood by the client, and
    /// data containing 0xFF survives in both directions.
    #[test]
    fn client_and_server_end_to_end() {
        let mut port = FakePort::default();
        let mut st = PeerComState::default();
        let mut server_parser = Parser::new();
        let mut client_parser = Parser::new();

        let mut wire = client_line_commands(
            None,
            &SerialConfig {
                baud: 9600,
                ..line()
            },
        );
        wire.extend(escape(&[0x01, 0xFF, 0x02]));
        // Deliver in 3-byte pieces.
        let mut cmds = Vec::new();
        let mut got = Vec::new();
        for piece in wire.chunks(3) {
            for it in server_parser.feed(piece) {
                match it {
                    Item::Sub { opt, payload } if opt == OPT_COM_PORT => {
                        cmds.push(parse_com(&payload).unwrap().1)
                    }
                    Item::Data(d) => got.extend(d),
                    other => panic!("{other:?}"),
                }
            }
        }
        assert_eq!(got, vec![0x01, 0xFF, 0x02]);
        let out = handle_server_commands(&mut port, &mut st, "c", &cmds);
        assert_eq!(port.line().baud, 9600);
        let mut back = out.reply.clone();
        back.extend(escape(&[0xFF, 0xFF]));
        let items = client_parser.feed(&back);
        assert_eq!(data(&items), vec![0xFF, 0xFF]);
        let replies: Vec<ComCmd> = items
            .iter()
            .filter_map(|i| match i {
                Item::Sub { payload, .. } => {
                    let (from_server, c) = parse_com(payload).unwrap();
                    assert!(from_server);
                    Some(c)
                }
                _ => None,
            })
            .collect();
        assert_eq!(replies[0], ComCmd::SetBaud(9600));
    }
}
