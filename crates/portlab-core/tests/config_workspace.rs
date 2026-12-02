//! Workspace files: save/load round trip, migration, error reporting.

use portlab_core::config::{load_workspace, migrate, save_workspace};
use portlab_core::{
    DataFormat, ErrorCode, Framing, Macro, Payload, SessionConfig, TcpClientConfig,
    TransportConfig, ViewSettings, Workspace, WorkspaceSession, WORKSPACE_SCHEMA,
};
use std::fs;

fn sample() -> Workspace {
    Workspace {
        schema: 0, // save_workspace must write the current schema anyway
        name: "Phòng lab".into(),
        description: Some("Thử nghiệm".into()),
        sessions: vec![WorkspaceSession {
            config: SessionConfig {
                name: Some("Gateway".into()),
                transport: TransportConfig::TcpClient(TcpClientConfig {
                    host: "192.168.1.10".into(),
                    port: 502,
                    auto_reconnect: true,
                    reconnect_interval_ms: 2000,
                    connect_timeout_ms: 5000,
                }),
                framing: Framing::Delimiter {
                    delimiter: vec![b'\r', b'\n'],
                    include: true,
                    timeout_ms: Some(100),
                },
            },
            device: None,
            view: ViewSettings::default(),
            auto_connect: true,
        }],
        macros: vec![Macro {
            id: "m1".into(),
            label: "Ping".into(),
            key: Some("F1".into()),
            payload: Payload {
                data: "PING".into(),
                format: DataFormat::Ascii,
                ..Default::default()
            },
            repeat_ms: None,
        }],
        highlights: vec![],
        auto_responses: vec![],
        decoders: vec!["nmea".into()],
        layout: serde_json::json!({"grid": {"root": 1}}),
    }
}

#[test]
fn save_load_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sub/dir/lab.portlab.json");
    let ws = sample();
    save_workspace(&path, &ws).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("\n  \"schema\": 1"),
        "pretty + current schema: {text}"
    );
    assert!(text.contains("\"autoConnect\": true"));
    let loaded = load_workspace(&path).unwrap();
    assert_eq!(
        loaded,
        Workspace {
            schema: WORKSPACE_SCHEMA,
            ..ws
        }
    );
    // Overwrite works (atomic replace).
    let mut ws2 = loaded.clone();
    ws2.name = "Lab 2".into();
    save_workspace(&path, &ws2).unwrap();
    assert_eq!(load_workspace(&path).unwrap().name, "Lab 2");
}

#[test]
fn missing_fields_default_and_name_from_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("bench.portlab.json");
    fs::write(&path, "\u{feff}{\"macros\": []}").unwrap();
    let ws = load_workspace(&path).unwrap();
    assert_eq!(ws.name, "bench");
    assert_eq!(ws.schema, WORKSPACE_SCHEMA);
    assert!(ws.sessions.is_empty());
    assert_eq!(ws.layout, serde_json::Value::Null);

    // Session with only the required parts.
    let path = tmp.path().join("s.portlab.json");
    fs::write(
        &path,
        r#"{"name":"S","sessions":[{"config":{"transport":{"type":"serial","port":"COM3","baud":9600}}}]}"#,
    )
    .unwrap();
    let ws = load_workspace(&path).unwrap();
    let s = &ws.sessions[0];
    assert!(!s.auto_connect);
    assert_eq!(s.config.framing, Framing::default());
    match &s.config.transport {
        TransportConfig::Serial(c) => {
            assert_eq!(c.data_bits, 8);
            assert_eq!(c.stop_bits, 1);
        }
        other => panic!("unexpected transport {other:?}"),
    }
}

#[test]
fn newer_schema_is_rejected_clearly() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("future.portlab.json");
    fs::write(&path, r#"{"schema": 7, "name": "Future"}"#).unwrap();
    let e = load_workspace(&path).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidConfig);
    assert!(
        e.message.contains("newer version of PortLab"),
        "{}",
        e.message
    );
    assert!(e.message.contains("future.portlab.json"), "{}", e.message);
}

#[test]
fn bad_files_give_clear_errors() {
    let tmp = tempfile::tempdir().unwrap();

    let e = load_workspace(&tmp.path().join("missing.portlab.json")).unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);

    let path = tmp.path().join("broken.portlab.json");
    fs::write(&path, "{\n  \"name\": \"x\",\n  oops\n}").unwrap();
    let e = load_workspace(&path).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidConfig);
    assert!(e.message.contains("line 3"), "{}", e.message);

    let path = tmp.path().join("binary.portlab.json");
    fs::write(&path, [0xFFu8, 0xFE, 0x00, 0x01]).unwrap();
    assert_eq!(
        load_workspace(&path).unwrap_err().code,
        ErrorCode::InvalidConfig
    );

    let path = tmp.path().join("typed.portlab.json");
    fs::write(
        &path,
        r#"{"name":"x","sessions":[{"config":{"transport":{"type":"warp"}}}]}"#,
    )
    .unwrap();
    let e = load_workspace(&path).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidConfig);
    assert!(e.message.contains("`sessions[0]`"), "{}", e.message);

    assert_eq!(
        load_workspace(tmp.path()).unwrap_err().code,
        ErrorCode::InvalidInput
    );
}

#[test]
fn migrate_accepts_schemaless_and_rejects_non_objects() {
    let ws = migrate(serde_json::json!({"name": "Old", "decoders": ["modbus-rtu"]})).unwrap();
    assert_eq!(ws.schema, WORKSPACE_SCHEMA);
    assert_eq!(ws.decoders, vec!["modbus-rtu".to_string()]);
    assert!(migrate(serde_json::json!("hello")).is_err());
    assert!(migrate(serde_json::json!({"name": 5})).is_err());
}
