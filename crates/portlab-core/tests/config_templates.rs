//! Built-in templates: every template parses and has the expected shape.

use portlab_core::config::{builtin_templates, migrate};
use portlab_core::{Checksum, DataFormat, Framing, TransportConfig, WORKSPACE_SCHEMA};
use std::collections::HashSet;

const IDS: [&str; 5] = [
    "at-modem",
    "modbus-rtu",
    "iot-tcp-server",
    "nmea-gps",
    "udp-broadcast",
];

#[test]
fn all_templates_present_and_valid() {
    let t = builtin_templates();
    let ids: Vec<&str> = t.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, IDS);
    for info in &t {
        assert_eq!(info.source, "builtin");
        assert_eq!(info.workspace.schema, WORKSPACE_SCHEMA);
        assert!(!info.name.trim().is_empty(), "{}", info.id);
        assert!(!info.description.trim().is_empty(), "{}", info.id);
        assert!(
            info.name.chars().count() <= 40,
            "{}: name too long",
            info.id
        );
        assert!(
            info.description.chars().count() <= 120,
            "{}: description too long",
            info.id
        );
        assert_eq!(info.name, info.workspace.name);
        assert_eq!(info.workspace.sessions.len(), 1, "{}", info.id);

        // Round trip through JSON keeps the workspace intact.
        let json = serde_json::to_value(&info.workspace).unwrap();
        assert_eq!(migrate(json).unwrap(), info.workspace, "{}", info.id);

        // Ids unique, F-keys unique and valid.
        let mut seen = HashSet::new();
        let mut keys = HashSet::new();
        for m in &info.workspace.macros {
            assert!(
                seen.insert(m.id.clone()),
                "{}: duplicate macro id {}",
                info.id,
                m.id
            );
            if let Some(k) = &m.key {
                let n: u8 = k
                    .strip_prefix('F')
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                assert!((1..=12).contains(&n), "{}: bad key {k}", info.id);
                assert!(keys.insert(k.clone()), "{}: duplicate key {k}", info.id);
            }
            // NMEA sentences carry a correct *XX checksum.
            if let Some(body) = m.payload.data.strip_prefix('$') {
                let (sentence, cs) = body.split_once('*').expect("NMEA checksum");
                let x = sentence.bytes().fold(0u8, |a, b| a ^ b);
                assert_eq!(format!("{x:02X}"), cs, "{}: {}", info.id, m.payload.data);
            }
        }
        for h in &info.workspace.highlights {
            assert!(
                ["danger", "warning", "success", "accent", "purple", "pink", "teal"]
                    .contains(&h.color.as_str()),
                "{}: color {}",
                info.id,
                h.color
            );
            if h.kind == portlab_core::MatchKind::Regex {
                regex::Regex::new(&h.pattern).unwrap_or_else(|e| panic!("{}: {e}", info.id));
            }
        }
        for r in &info.workspace.auto_responses {
            regex::Regex::new(&r.pattern).unwrap();
        }
    }
}

#[test]
fn template_specifics() {
    let t = builtin_templates();
    let get = |id: &str| t.iter().find(|t| t.id == id).unwrap().workspace.clone();

    let at = get("at-modem");
    match &at.sessions[0].config.transport {
        TransportConfig::Serial(c) => assert_eq!(c.baud, 115200),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        &at.sessions[0].config.framing,
        Framing::Delimiter { delimiter, .. } if delimiter == b"\r\n"
    ));
    assert!(at.macros.iter().any(|m| m.payload.data == "AT+GMR"));
    assert!(at.highlights.iter().any(|h| h.color == "success"));
    assert!(at.highlights.iter().any(|h| h.color == "danger"));

    let mb = get("modbus-rtu");
    match &mb.sessions[0].config.transport {
        TransportConfig::Serial(c) => {
            assert_eq!((c.baud, c.data_bits, c.stop_bits), (9600, 8, 1));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        mb.sessions[0].config.framing,
        Framing::Timeout { .. }
    ));
    assert_eq!(mb.decoders, vec!["modbus-rtu".to_string()]);
    assert!(mb.macros.iter().all(
        |m| m.payload.format == DataFormat::Hex && m.payload.checksum == Checksum::Crc16Modbus
    ));
    assert!(mb
        .macros
        .iter()
        .any(|m| m.payload.data == "01 03 00 00 00 0A"));

    let tcp = get("iot-tcp-server");
    match &tcp.sessions[0].config.transport {
        TransportConfig::TcpServer(c) => assert_eq!((c.bind.as_str(), c.port), ("0.0.0.0", 5000)),
        other => panic!("{other:?}"),
    }
    let rule = &tcp.auto_responses[0];
    let re = regex::Regex::new(&rule.pattern).unwrap();
    assert!(re.is_match("PING\n") && re.is_match("PING\r\n") && !re.is_match("PINGS\n"));
    assert_eq!(rule.response.data, "PONG");
    assert_eq!(rule.response.line_ending, portlab_core::LineEnding::Lf);

    let gps = get("nmea-gps");
    assert_eq!(gps.decoders, vec!["nmea".to_string()]);
    let gga = regex::Regex::new(&gps.highlights[0].pattern).unwrap();
    assert!(gga.is_match("$GPGGA,123519,4807.038,N"));
    assert!(gga.is_match("$GNGGA,1"));

    let udp = get("udp-broadcast");
    match &udp.sessions[0].config.transport {
        TransportConfig::Udp(c) => {
            assert_eq!(c.local_port, 5005);
            assert!(c.broadcast);
            assert_eq!(c.remote_host.as_deref(), Some("255.255.255.255"));
            assert_eq!(c.remote_port, Some(5005));
        }
        other => panic!("{other:?}"),
    }
}
