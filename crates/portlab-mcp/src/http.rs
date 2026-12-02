//! Streamable-HTTP MCP endpoint for the desktop app: `http://127.0.0.1:<port>/mcp`.
//!
//! Security: bound to the IPv4 loopback only, every request needs
//! `Authorization: Bearer <token>` (constant-time compare), browser requests from
//! non-localhost origins are rejected (DNS-rebinding protection; rmcp also checks
//! the `Host` header against loopback names).

use crate::server::{ClientTracker, PortLabMcp};
use crate::ActivityFn;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use portlab_core::Engine;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub const MCP_PATH: &str = "/mcp";
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

/// A running HTTP MCP server. Dropping it stops the server (without waiting).
pub struct McpHttpHandle {
    addr: SocketAddr,
    ct: CancellationToken,
    task: Option<JoinHandle<()>>,
    sessions: Arc<LocalSessionManager>,
    tracker: Arc<ClientTracker>,
}

impl McpHttpHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
    pub fn port(&self) -> u16 {
        self.addr.port()
    }
    /// "http://127.0.0.1:47820/mcp".
    pub fn url(&self) -> String {
        format!("http://{}{MCP_PATH}", self.addr)
    }
    /// Connected AI clients: live MCP sessions plus session-less (2026-07-28+)
    /// clients seen in the last five minutes.
    pub async fn clients(&self) -> usize {
        self.sessions.sessions.read().await.len() + self.tracker.count()
    }
    /// Stops accepting connections, ends MCP sessions and frees the port.
    pub async fn shutdown(mut self) {
        self.ct.cancel();
        if let Some(mut task) = self.task.take() {
            if tokio::time::timeout(SHUTDOWN_GRACE, &mut task)
                .await
                .is_err()
            {
                task.abort();
                let _ = task.await;
            }
        }
    }
}

impl Drop for McpHttpHandle {
    fn drop(&mut self) {
        self.ct.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

struct Guard {
    token: String,
}

/// Starts the server on `127.0.0.1:port` (0 = any free port).
/// Fails with `AddrInUse` if the port is taken.
pub async fn serve_http(
    engine: Arc<Engine>,
    port: u16,
    token: String,
    activity: Option<ActivityFn>,
) -> std::io::Result<McpHttpHandle> {
    if token.len() < 16 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "MCP token is too short",
        ));
    }
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let addr = listener.local_addr()?;
    let ct = CancellationToken::new();
    let sessions = Arc::new(LocalSessionManager::default());
    let tracker = Arc::new(ClientTracker::default());

    let server = PortLabMcp::new(engine, activity)
        .with_mode("app")
        .with_tracker(tracker.clone());
    let config = StreamableHttpServerConfig::default()
        .with_cancellation_token(ct.child_token())
        .with_allowed_hosts(["localhost", "127.0.0.1", "::1", "[::1]"])
        .with_allowed_origins([
            "http://localhost:*",
            "https://localhost:*",
            "http://127.0.0.1:*",
            "https://127.0.0.1:*",
            "http://[::1]:*",
            "https://[::1]:*",
        ])
        .enforce_origin_validation();
    let service: StreamableHttpService<PortLabMcp, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), sessions.clone(), config);

    let guard = Arc::new(Guard { token });
    let router = axum::Router::new()
        .nest_service(MCP_PATH, service)
        .layer(axum::middleware::from_fn_with_state(guard, check_request));

    let shutdown = ct.clone();
    let task = tokio::spawn(async move {
        let res = axum::serve(listener, router)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await;
        if let Err(e) = res {
            tracing::warn!("MCP HTTP server stopped: {e}");
        }
    });
    tracing::info!(%addr, "MCP HTTP server listening");
    Ok(McpHttpHandle {
        addr,
        ct,
        task: Some(task),
        sessions,
        tracker,
    })
}

async fn check_request(State(g): State<Arc<Guard>>, req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        if !is_local_origin(origin) {
            return (StatusCode::FORBIDDEN, "Forbidden: origin not allowed").into_response();
        }
    }
    let authorized = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let (scheme, rest) = v.trim().split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim())
        })
        .is_some_and(|t| ct_eq(t.as_bytes(), g.token.as_bytes()));
    if !authorized {
        let mut resp = (
            StatusCode::UNAUTHORIZED,
            "Unauthorized: send the PortLab MCP token as \"Authorization: Bearer <token>\" (PortLab → Settings → AI control).",
        )
            .into_response();
        resp.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"PortLab\""),
        );
        return resp;
    }
    next.run(req).await
}

/// Constant-time equality (length is not secret: tokens have a fixed length).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `http(s)://localhost|127.0.0.1|[::1][:port]`.
fn is_local_origin(origin: &HeaderValue) -> bool {
    let Ok(o) = origin.to_str() else {
        return false;
    };
    let Some(rest) = o
        .strip_prefix("http://")
        .or_else(|| o.strip_prefix("https://"))
    else {
        return false;
    };
    let host = if let Some(v6) = rest.strip_prefix('[') {
        match v6.split_once(']') {
            Some((h, tail)) if tail.is_empty() || tail.starts_with(':') => h,
            _ => return false,
        }
    } else {
        rest.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        let ok = |s: &str| is_local_origin(&HeaderValue::from_str(s).unwrap());
        assert!(ok("http://localhost:3000"));
        assert!(ok("http://127.0.0.1"));
        assert!(ok("https://[::1]:8443"));
        assert!(!ok("http://evil.com"));
        assert!(!ok("http://localhost.evil.com"));
        assert!(!ok("null"));
        assert!(!ok("file://"));
    }

    #[test]
    fn constant_time_eq() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
    }
}
