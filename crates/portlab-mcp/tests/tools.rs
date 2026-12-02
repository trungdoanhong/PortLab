//! In-process MCP client ↔ PortLabMcp over an in-memory pipe.

mod common;

use common::*;
use serde_json::json;
use std::time::Duration;

const ALL_TOOLS: &[&str] = &[
    "get_status",
    "list_ports",
    "set_port_alias",
    "detect_baud",
    "open_serial",
    "open_tcp_client",
    "open_tcp_server",
    "open_udp",
    "open_serial_proxy",
    "open_serial_tap",
    "share_serial_port",
    "create_virtual_port",
    "list_startup_sessions",
    "remove_startup_session",
    "list_sessions",
    "close_session",
    "rename_session",
    "set_framing",
    "send",
    "send_and_wait",
    "read",
    "wait_for",
    "set_signals",
    "send_break",
    "start_repeat",
    "stop_repeat",
    "send_file",
    "clear_log",
    "export_log",
    "start_file_log",
    "stop_file_log",
    "get_auto_responses",
    "set_auto_responses",
    "start_bridge",
    "stop_bridge",
    "list_bridges",
    "run_script",
    "stop_script",
    "list_decoders",
    "decode",
    "get_settings",
    "update_settings",
    "list_templates",
    "get_template",
    "list_plugins",
    "reload_plugins",
];

#[tokio::test(flavor = "multi_thread")]
async fn lists_all_tools_with_object_schemas() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = connect(engine(dir.path())).await;
    let info = client.peer_info().expect("server info");
    assert!(info
        .instructions
        .as_deref()
        .unwrap_or("")
        .contains("send_and_wait"));
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    for t in ALL_TOOLS {
        assert!(names.contains(t), "missing tool {t}");
    }
    assert_eq!(tools.len(), ALL_TOOLS.len(), "{names:?}");
    for t in &tools {
        assert_eq!(
            t.input_schema.get("type"),
            Some(&json!("object")),
            "{}",
            t.name
        );
        assert!(
            t.description.as_deref().is_some_and(|d| d.len() > 10),
            "{}",
            t.name
        );
        // Round-trips as JSON (valid schema object).
        serde_json::to_string(&*t.input_schema).unwrap();
    }
    let send = tools.iter().find(|t| t.name == "send_and_wait").unwrap();
    let props = send.input_schema.get("properties").unwrap();
    for p in ["session", "data", "expect", "timeout_ms", "idle_ms"] {
        assert!(props.get(p).is_some(), "send_and_wait.{p}");
    }
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn tcp_round_trip_read_cursor_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let (client, activity) = connect(eng.clone()).await;

    // send_and_wait against an echo server.
    let echo = echo_server().await;
    let s = call(
        &client,
        "open_tcp_client",
        json!({"host": "127.0.0.1", "port": echo, "name": "echo"}),
    )
    .await;
    let echo_id = s["id"].as_u64().unwrap();
    assert_eq!(s["state"], "connected");
    let r = call(
        &client,
        "send_and_wait",
        json!({"session": echo_id, "data": "hello\\r\\n", "format": "escaped", "expect": "hello", "timeout_ms": 3000}),
    )
    .await;
    assert_eq!(r["matched"], true, "{r}");
    assert_eq!(r["sentBytes"], 7);
    assert!(r["text"].as_str().unwrap().contains("hello\\r\\n"), "{r}");
    assert!(r["txSeq"]["first"].as_u64().is_some());

    // Without expect: returns after the reply goes quiet.
    let r = call(
        &client,
        "send_and_wait",
        json!({"session": echo_id, "data": "ping", "idle_ms": 100}),
    )
    .await;
    assert_eq!(r["timedOut"], false, "{r}");
    assert_eq!(r["text"], "ping");

    // Two sessions: TCP server + client to it.
    let srv = call(
        &client,
        "open_tcp_server",
        json!({"port": 0, "bind": "127.0.0.1"}),
    )
    .await;
    let srv_id = srv["id"].as_u64().unwrap();
    let port = srv["config"]["port"].as_u64().unwrap();
    assert!(port > 0);
    let cli = call(
        &client,
        "open_tcp_client",
        json!({"host": "127.0.0.1", "port": port}),
    )
    .await;
    let cli_id = cli["id"].as_u64().unwrap();
    // Wait for the server to see its client.
    for _ in 0..50 {
        if !eng.sessions.info(srv_id as u32).unwrap().peers.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let first = call(&client, "read", json!({"session": srv_id, "after_seq": 0})).await;
    let cursor = first["nextCursor"].as_u64().unwrap_or(0);

    let sent = call(
        &client,
        "send",
        json!({"session": cli_id, "data": "01 02 FF", "format": "hex"}),
    )
    .await;
    assert_eq!(sent["bytes"], 3);
    let w = call(&client, "wait_for", json!({"session": srv_id, "pattern": "01 02 FF", "kind": "hex", "timeout_ms": 3000, "after_seq": cursor})).await;
    assert_eq!(w["matched"], true, "{w}");

    let r1 = call(
        &client,
        "read",
        json!({"session": srv_id, "after_seq": cursor, "encoding": "both"}),
    )
    .await;
    let frames = r1["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 1, "{r1}");
    assert_eq!(frames[0]["dir"], "rx");
    assert_eq!(frames[0]["hex"], "01 02 FF");
    assert!(frames[0]["peer"]
        .as_str()
        .unwrap()
        .starts_with("127.0.0.1:"));
    let cursor2 = r1["nextCursor"].as_u64().unwrap();

    call(&client, "send", json!({"session": cli_id, "data": "more"})).await;
    call(
        &client,
        "wait_for",
        json!({"session": srv_id, "pattern": "more", "after_seq": cursor2, "timeout_ms": 3000}),
    )
    .await;
    let r2 = call(
        &client,
        "read",
        json!({"session": srv_id, "after_seq": cursor2}),
    )
    .await;
    let frames = r2["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 1, "only the new frame: {r2}");
    assert_eq!(frames[0]["text"], "more");
    let empty = call(
        &client,
        "read",
        json!({"session": srv_id, "after_seq": r2["nextCursor"]}),
    )
    .await;
    assert!(empty["frames"].as_array().unwrap().is_empty());
    assert_eq!(empty["nextCursor"], r2["nextCursor"]);
    let last = call(&client, "read", json!({"session": srv_id, "last": 1})).await;
    assert_eq!(last["frames"][0]["text"], "more");

    // Errors are tool results with the core error code.
    let bad = call_raw(
        &client,
        "send",
        json!({"session": cli_id, "data": "zz", "format": "hex"}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("invalidInput"), "{}", text(&bad));
    let missing = call_raw(&client, "read", json!({"session": 999})).await;
    assert_eq!(missing.is_error, Some(true));
    assert!(text(&missing).contains("notFound"), "{}", text(&missing));

    // Activity is reported, with the session for session calls.
    {
        let log = activity.lock().unwrap();
        let open = log.iter().find(|a| a.tool == "open_tcp_client").unwrap();
        assert!(open.ok);
        assert_eq!(open.session, Some(echo_id as u32));
        let failed = log.iter().find(|a| a.tool == "send" && !a.ok).unwrap();
        assert_eq!(failed.session, Some(cli_id as u32));
    }

    call(&client, "close_session", json!({"session": cli_id})).await;
    call(&client, "close_session", json!({"session": srv_id})).await;
    call(&client, "close_session", json!({"session": echo_id})).await;
    assert!(eng.list_sessions().is_empty());
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_cannot_touch_mcp_access() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let (client, _) = connect(eng.clone()).await;

    for patch in [
        json!({"mcpEnabled": true}),
        json!({"mcpPort": 1234}),
        json!({"theme": "dark", "mcpEnabled": false}),
    ] {
        let r = call_raw(&client, "update_settings", json!({ "patch": patch })).await;
        assert_eq!(r.is_error, Some(true), "{}", text(&r));
        assert!(text(&r).contains("permissionDenied"), "{}", text(&r));
    }
    assert_eq!(eng.get_settings().theme, portlab_core::Theme::System);

    let r = call(
        &client,
        "update_settings",
        json!({"patch": {"theme": "dark", "fontSize": 15}}),
    )
    .await;
    assert_eq!(r["theme"], "dark");
    assert_eq!(eng.get_settings().theme, portlab_core::Theme::Dark);
    assert_eq!(eng.get_settings().font_size, 15);
    assert!(!eng.get_settings().mcp_enabled);

    let bad = call_raw(
        &client,
        "update_settings",
        json!({"patch": {"fontSize": "big"}}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));

    let s = call(&client, "get_settings", json!(null)).await;
    assert_eq!(s["mcpEnabled"], false);
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn misc_tools() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let (client, activity) = connect(eng.clone()).await;

    let st = call(&client, "get_status", json!(null)).await;
    assert_eq!(st["mode"], "app");
    assert_eq!(st["version"], portlab_mcp::VERSION);

    let d = call(&client, "list_decoders", json!(null)).await;
    assert!(!d["decoders"].as_array().unwrap().is_empty());
    let dec = call(
        &client,
        "decode",
        json!({"decoder": "modbus-rtu", "data_hex": "01 03 00 00 00 0A C5 CD"}),
    )
    .await;
    assert_eq!(dec["valid"], true, "{dec}");

    let t = call(&client, "list_templates", json!(null)).await;
    if let Some(first) = t["templates"].as_array().unwrap().first() {
        let full = call(&client, "get_template", json!({"id": first["id"]})).await;
        assert_eq!(full["id"], first["id"]);
    }

    let rules = json!({"rules": [{"name": "pong", "pattern": "ping", "response": {"data": "pong", "line_ending": "lf"}}]});
    call(&client, "set_auto_responses", rules).await;
    let got = call(&client, "get_auto_responses", json!(null)).await;
    assert_eq!(got["rules"][0]["name"], "pong");
    assert_eq!(eng.get_auto_responses().len(), 1);

    let r = call(
        &client,
        "run_script",
        json!({"code": "log('hi from script');"}),
    )
    .await;
    assert_eq!(r["done"], true, "{r}");
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["logs"].to_string().contains("hi from script"), "{r}");

    let udp = call(
        &client,
        "open_udp",
        json!({"local_port": 0, "bind": "127.0.0.1"}),
    )
    .await;
    let id = udp["id"].as_u64().unwrap();
    let path = dir.path().join("log.csv");
    let e = call(&client, "export_log", json!({"session": id, "path": path})).await;
    assert_eq!(e["format"], "csv");
    assert!(path.exists());
    let rel = call_raw(
        &client,
        "export_log",
        json!({"session": id, "path": "relative.txt"}),
    )
    .await;
    assert_eq!(rel.is_error, Some(true));

    // Invalid arguments are rejected before reaching a tool, and still reported.
    let r = client
        .call_tool(
            rmcp::model::CallToolRequestParams::new("send")
                .with_arguments(json!({"session": "x"}).as_object().unwrap().clone()),
        )
        .await;
    match r {
        Err(_) => {}
        Ok(res) => assert_eq!(res.is_error, Some(true)),
    }
    assert!(activity
        .lock()
        .unwrap()
        .iter()
        .any(|a| a.tool == "send" && !a.ok));
    client.cancel().await.unwrap();
}
