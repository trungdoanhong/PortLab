//! The `portlab-mcp` binary over stdio: proxy to a running "app" (an HTTP server
//! started by the test) and headless mode.

mod common;

use common::*;
use rmcp::ServiceExt;
use serde_json::json;
use std::process::Stdio;
use tokio::process::Command;

fn spawn(args: &[&str], data_dir: &std::path::Path) -> tokio::process::Child {
    Command::new(env!("CARGO_BIN_EXE_portlab-mcp"))
        .args(args)
        .arg("--data-dir")
        .arg(data_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn portlab-mcp")
}

async fn stdio_client(child: &mut tokio::process::Child) -> Client {
    let stdout = child.stdout.take().unwrap();
    let stdin = child.stdin.take().unwrap();
    client_config()
        .serve((stdout, stdin))
        .await
        .expect("initialize over stdio")
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_mode_proxies_to_running_app() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let token = portlab_mcp::generate_token();
    let handle = portlab_mcp::serve_http(eng.clone(), 0, token.clone(), None)
        .await
        .unwrap();
    portlab_mcp::write_discovery(
        dir.path(),
        &portlab_mcp::Discovery {
            url: handle.url(),
            token,
            pid: std::process::id(),
            version: portlab_mcp::VERSION.into(),
        },
    )
    .unwrap();

    let mut child = spawn(&[], dir.path());
    let client = stdio_client(&mut child).await;
    let info = client.peer_info().unwrap();
    assert!(info
        .instructions
        .as_deref()
        .unwrap()
        .contains("send_and_wait"));
    assert_eq!(client.list_all_tools().await.unwrap().len(), 39);

    // Calls reach the app's engine (the visible app), not a private one.
    let st = call(&client, "get_status", json!(null)).await;
    assert_eq!(st["mode"], "app");
    let s = call(
        &client,
        "open_tcp_server",
        json!({"port": 0, "bind": "127.0.0.1"}),
    )
    .await;
    let id = s["id"].as_u64().unwrap() as u32;
    assert!(eng.list_sessions().iter().any(|x| x.id == id));
    // Tool errors pass through unchanged.
    let bad = call_raw(
        &client,
        "send",
        json!({"session": id, "data": "zz", "format": "hex"}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));
    assert!(text(&bad).contains("invalidInput"));

    let _ = client.cancel().await;
    let _ = child.wait().await;
    handle.shutdown().await;
    eng.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_mode_fails_without_app_and_headless_works() {
    let dir = tempfile::tempdir().unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_portlab-mcp"))
        .args(["mcp", "--connect", "--data-dir"])
        .arg(dir.path())
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty(), "stdout must stay clean");
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot connect"));

    // Auto mode with a stale discovery file falls back to headless.
    portlab_mcp::write_discovery(
        dir.path(),
        &portlab_mcp::Discovery {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "0".repeat(64),
            pid: u32::MAX - 1,
            version: "0".into(),
        },
    )
    .unwrap();
    let mut child = spawn(&["mcp"], dir.path());
    let client = stdio_client(&mut child).await;
    let st = call(&client, "get_status", json!(null)).await;
    assert_eq!(st["mode"], "headless");
    let _ = client.cancel().await;
    let _ = child.wait().await;
}
