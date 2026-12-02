#![allow(dead_code)]

use portlab_core::Engine;
use portlab_mcp::{McpActivity, PortLabMcp};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub type Client = RunningService<RoleClient, ClientConfig>;

pub fn client_config() -> ClientConfig {
    ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("portlab-test", "0.0.0"),
    )
}

pub fn engine(dir: &std::path::Path) -> Arc<Engine> {
    Engine::new(dir.to_path_buf()).expect("engine")
}

/// In-process client ↔ server over an in-memory duplex pipe.
pub async fn connect(engine: Arc<Engine>) -> (Client, Arc<Mutex<Vec<McpActivity>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    let server = PortLabMcp::new(
        engine,
        Some(Arc::new(move |a: McpActivity| sink.lock().unwrap().push(a))),
    );
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(s) = server.serve(server_io).await {
            let _ = s.waiting().await;
        }
    });
    let client = client_config().serve(client_io).await.expect("client");
    (client, log)
}

pub async fn call_raw(client: &Client, tool: &str, args: Value) -> CallToolResult {
    let params = match args {
        Value::Object(m) => CallToolRequestParams::new(tool.to_string()).with_arguments(m),
        Value::Null => CallToolRequestParams::new(tool.to_string()),
        other => panic!("bad args {other}"),
    };
    client.call_tool(params).await.expect("call_tool")
}

pub fn text(r: &CallToolResult) -> String {
    r.content
        .first()
        .and_then(|c| c.as_text())
        .map(|t| t.text.clone())
        .expect("text content")
}

/// JSON part of a tool result (second line onward).
pub fn data(r: &CallToolResult) -> Value {
    let t = text(r);
    let json = t.split_once('\n').map(|x| x.1).unwrap_or("null");
    serde_json::from_str(json).unwrap_or_else(|e| panic!("bad json in {t}: {e}"))
}

/// Calls a tool and asserts success; returns its JSON.
pub async fn call(client: &Client, tool: &str, args: Value) -> Value {
    let r = call_raw(client, tool, args).await;
    assert_ne!(r.is_error, Some(true), "{tool} failed: {}", text(&r));
    data(&r)
}

/// Tiny TCP echo server; returns its port.
pub async fn echo_server() -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    port
}
