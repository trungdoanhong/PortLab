//! Streamable-HTTP server: auth, origin check, real MCP calls, shutdown.

mod common;

use common::*;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ServiceExt;
use serde_json::json;
use std::sync::{Arc, Mutex};

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;

async fn post(url: &str, auth: Option<&str>, origin: Option<&str>) -> reqwest::StatusCode {
    portlab_mcp::ensure_tls_provider();
    let mut req = reqwest::Client::new()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(INIT);
    if let Some(a) = auth {
        req = req.header("authorization", a);
    }
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    req.send().await.expect("request").status()
}

#[tokio::test(flavor = "multi_thread")]
async fn http_auth_calls_and_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let token = portlab_mcp::generate_token();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let handle = portlab_mcp::serve_http(
        eng.clone(),
        0,
        token.clone(),
        Some(Arc::new(move |a| sink.lock().unwrap().push(a))),
    )
    .await
    .expect("serve");
    let url = handle.url();
    let port = handle.port();
    assert!(
        url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp"),
        "{url}"
    );

    // Auth.
    assert_eq!(post(&url, None, None).await, 401);
    assert_eq!(post(&url, Some("Bearer wrong"), None).await, 401);
    assert_eq!(
        post(&url, Some(&token), None).await,
        401,
        "missing Bearer scheme"
    );
    let wrong_len = format!("Bearer {}x", token);
    assert_eq!(post(&url, Some(&wrong_len), None).await, 401);
    // DNS-rebinding protection: a foreign web page cannot call it even with the token.
    let bearer = format!("Bearer {token}");
    assert_eq!(
        post(&url, Some(&bearer), Some("http://evil.example")).await,
        403
    );
    assert!(post(&url, Some(&bearer), Some("http://localhost:3000"))
        .await
        .is_success());
    assert!(post(&url, Some(&bearer), None).await.is_success());

    // Real MCP client with the token.
    portlab_mcp::ensure_tls_provider();
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url.clone()).auth_header(token.clone()),
    );
    let client = client_config().serve(transport).await.expect("initialize");
    let info = client.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "portlab");
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.len() >= 39);
    let r = call(&client, "get_status", json!(null)).await;
    assert_eq!(r["mode"], "app");
    let s = call(
        &client,
        "open_tcp_server",
        json!({"port": 0, "bind": "127.0.0.1"}),
    )
    .await;
    assert_eq!(eng.list_sessions().len(), 1);
    assert_eq!(eng.list_sessions()[0].id as u64, s["id"].as_u64().unwrap());
    assert!(handle.clients().await >= 1, "connected client is counted");
    assert!(seen
        .lock()
        .unwrap()
        .iter()
        .any(|a| a.tool == "open_tcp_server" && a.ok));

    // A client with the wrong token cannot initialize.
    let bad = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url.clone()).auth_header("nope".to_string()),
    );
    assert!(client_config().serve(bad).await.is_err());

    let _ = client.cancel().await;
    handle.shutdown().await;

    // Port is free again and nothing answers.
    let again = tokio::net::TcpListener::bind(("127.0.0.1", port)).await;
    assert!(again.is_ok(), "port {port} still in use: {:?}", again.err());
    drop(again);
    eng.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn port_in_use_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let eng = engine(dir.path());
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let err = portlab_mcp::serve_http(eng, port, portlab_mcp::generate_token(), None)
        .await
        .err()
        .expect("must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
}
