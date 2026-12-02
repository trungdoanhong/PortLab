//! Turning core data into compact JSON an AI can read.

use crate::params::EncodingArg;
use portlab_core::pipeline::{escape_for_display, to_hex};
use portlab_core::{
    Direction, Frame, PortInfo, SerialConfig, SessionInfo, SessionState, ShareNet, TransportConfig,
};
use serde_json::{json, Map, Value};

/// Budget for the variable part (frames, logs) of one tool result.
pub const MAX_OUTPUT_BYTES: usize = 60 * 1024;
/// A single frame's rendered text/hex is cut at this many bytes.
const MAX_FRAME_FIELD: usize = 16 * 1024;

/// "2026-12-02T10:21:04.561234Z".
pub fn iso_ts(us: u64) -> String {
    i64::try_from(us)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_micros)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
        .unwrap_or_else(|| us.to_string())
}

pub fn dir_str(d: Direction) -> &'static str {
    match d {
        Direction::Tx => "tx",
        Direction::Rx => "rx",
    }
}

pub fn state_str(s: SessionState) -> &'static str {
    match s {
        SessionState::Connecting => "connecting",
        SessionState::Connected => "connected",
        SessionState::Reconnecting => "reconnecting",
        SessionState::Closed => "closed",
        SessionState::Error => "error",
    }
}

/// Text rendering of bytes: lossy UTF-8, non-printables escaped.
pub fn text_of(data: &[u8]) -> String {
    escape_for_display(data)
}

fn cut(mut s: String, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s, false);
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s.push('…');
    (s, true)
}

pub fn frame_json(f: &Frame, enc: EncodingArg) -> Value {
    let mut m = Map::new();
    m.insert("seq".into(), json!(f.seq));
    m.insert("dir".into(), json!(dir_str(f.dir)));
    m.insert("ts".into(), json!(iso_ts(f.ts)));
    if let Some(p) = &f.peer {
        m.insert("peer".into(), json!(p));
    }
    m.insert("len".into(), json!(f.data.len()));
    let mut cut_any = false;
    if matches!(enc, EncodingArg::Text | EncodingArg::Both) {
        let (t, c) = cut(text_of(&f.data), MAX_FRAME_FIELD);
        cut_any |= c;
        m.insert("text".into(), json!(t));
    }
    if matches!(enc, EncodingArg::Hex | EncodingArg::Both) {
        let (h, c) = cut(to_hex(&f.data), MAX_FRAME_FIELD);
        cut_any |= c;
        m.insert("hex".into(), json!(h));
    }
    if cut_any {
        m.insert("cut".into(), json!(true));
    }
    Value::Object(m)
}

/// Renders frames in order until the output budget is used.
/// Returns (rendered, last included seq, truncated).
pub fn frames_json(frames: &[Frame], enc: EncodingArg) -> (Vec<Value>, Option<u64>, bool) {
    let mut out = Vec::with_capacity(frames.len());
    let mut used = 0usize;
    let mut last = None;
    for f in frames {
        let v = frame_json(f, enc);
        let size = v.to_string().len() + 1;
        if used + size > MAX_OUTPUT_BYTES && !out.is_empty() {
            return (out, last, true);
        }
        used += size;
        last = Some(f.seq);
        out.push(v);
    }
    (out, last, false)
}

/// "serial", "tcpClient", "tcpServer", "udp", "serialProxy", "serialTap", "serialShare",
/// "virtualShare".
pub fn transport_kind(t: &TransportConfig) -> &'static str {
    match t {
        TransportConfig::Serial(_) => "serial",
        TransportConfig::TcpClient(_) => "tcpClient",
        TransportConfig::TcpServer(_) => "tcpServer",
        TransportConfig::Udp(_) => "udp",
        TransportConfig::SerialProxy(_) => "serialProxy",
        TransportConfig::SerialTap(_) => "serialTap",
        TransportConfig::SerialShare(_) => "serialShare",
        TransportConfig::VirtualShare(_) => "virtualShare",
    }
}

/// "115200 8N1".
fn line(c: &SerialConfig) -> String {
    let parity = match c.parity {
        portlab_core::Parity::None => 'N',
        portlab_core::Parity::Odd => 'O',
        portlab_core::Parity::Even => 'E',
    };
    format!("{} {}{}{}", c.baud, c.data_bits, parity, c.stop_bits)
}

/// "tcp server 0.0.0.0:5000" / "tcp 10.0.0.5:4001" (+ " rfc2217").
fn share_net(n: &ShareNet, rfc2217: bool) -> String {
    let net = match n {
        ShareNet::TcpServer { bind, port, .. } => format!("tcp server {bind}:{port}"),
        ShareNet::TcpClient { host, port, .. } => format!("tcp {host}:{port}"),
    };
    if rfc2217 {
        format!("{net} rfc2217")
    } else {
        net
    }
}

/// "COM3 @ 115200 8N1", "tcp 192.168.1.5:23", "tcp server 0.0.0.0:5000", "udp 0.0.0.0:9000 → 10.0.0.2:9000",
/// "proxy App=/tmp/portlab-x ⇄ Device=/dev/x @ 115200 8N1", "tap A=/dev/a B=/dev/b @ 9600 8N1",
/// "share /dev/x @ 115200 8N1 ⇄ tcp server 0.0.0.0:5000", "virtual /tmp/portlab-net-h-1 ⇄ tcp h:1".
pub fn transport_target(t: &TransportConfig) -> String {
    match t {
        TransportConfig::Serial(c) => format!("{} @ {}", c.port, line(c)),
        TransportConfig::SerialProxy(c) => format!(
            "proxy {}={} ⇄ {}={} @ {}",
            c.app_name,
            c.virtual_port.as_deref().unwrap_or("?"),
            c.device_name,
            c.device.port,
            line(&c.device)
        ),
        TransportConfig::SerialTap(c) => format!(
            "tap {}={} {}={} @ {}",
            c.a_name,
            c.a.port,
            c.b_name,
            c.b.port,
            line(&c.a)
        ),
        TransportConfig::SerialShare(c) => format!(
            "share {} @ {} ⇄ {}",
            c.device.port,
            line(&c.device),
            share_net(&c.net, c.rfc2217)
        ),
        TransportConfig::VirtualShare(c) => format!(
            "virtual {} ⇄ {}",
            c.virtual_port.as_deref().unwrap_or("?"),
            share_net(&c.net, c.rfc2217)
        ),
        TransportConfig::TcpClient(c) => format!("tcp {}:{}", c.host, c.port),
        TransportConfig::TcpServer(c) => format!("tcp server {}:{}", c.bind, c.port),
        TransportConfig::Udp(c) => match (&c.remote_host, c.remote_port) {
            (Some(h), Some(p)) => format!("udp {}:{} → {h}:{p}", c.bind, c.local_port),
            _ => format!("udp {}:{}", c.bind, c.local_port),
        },
    }
}

pub fn session_json(s: &SessionInfo) -> Value {
    let mut v = json!({
        "id": s.id,
        "name": s.name,
        "type": transport_kind(&s.config.transport),
        "target": transport_target(&s.config.transport),
        "state": state_str(s.state),
        "framing": s.config.framing,
        "peers": s.peers,
        "stats": {
            "txBytes": s.stats.tx_bytes,
            "rxBytes": s.stats.rx_bytes,
            "txFrames": s.stats.tx_frames,
            "rxFrames": s.stats.rx_frames,
            "errors": s.stats.errors,
        },
        "config": s.config.transport,
    });
    if let (Some(id), Some(m)) = (&s.startup_id, v.as_object_mut()) {
        m.insert("startupId".into(), json!(id));
    }
    v
}

pub fn port_json(p: &PortInfo, in_use_by: Option<u32>) -> Value {
    let mut v = json!({
        "name": p.name,
        "friendlyName": p.friendly_name,
        "kind": p.kind,
    });
    let m = v.as_object_mut().expect("object");
    if let Some(vid) = p.vid {
        m.insert("vid".into(), json!(format!("{vid:04X}")));
    }
    if let Some(pid) = p.pid {
        m.insert("pid".into(), json!(format!("{pid:04X}")));
    }
    for (k, val) in [
        ("alias", &p.alias),
        ("aliasNote", &p.alias_note),
        ("chip", &p.chip),
        ("manufacturer", &p.manufacturer),
        ("product", &p.product),
        ("serialNumber", &p.serial_number),
    ] {
        if let Some(val) = val {
            m.insert(k.into(), json!(val));
        }
    }
    if let Some(id) = in_use_by {
        m.insert("openInSession".into(), json!(id));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        assert_eq!(iso_ts(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(iso_ts(1_500_000), "1970-01-01T00:00:01.500000Z");
    }

    #[test]
    fn frames_budget() {
        let big = Frame {
            session: 1,
            seq: 1,
            ts: 0,
            dir: Direction::Rx,
            data: vec![b'a'; 40_000],
            peer: None,
        };
        let frames: Vec<Frame> = (1..=10)
            .map(|i| Frame {
                seq: i,
                ..big.clone()
            })
            .collect();
        let (out, last, truncated) = frames_json(&frames, EncodingArg::Text);
        assert!(truncated);
        assert_eq!(out.len() as u64, last.unwrap());
        assert!(out.iter().all(|f| f["cut"] == json!(true)));
    }
}
