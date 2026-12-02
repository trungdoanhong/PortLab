//! `portlab mcp`: stdio MCP server.
//!
//! - **auto** (default): if the desktop app is running with AI control enabled
//!   (discovery file present, its process alive and the URL answering), proxy every
//!   request to it so the AI drives the visible app; otherwise run a headless engine.
//! - **headless**: always run an in-process engine (CI, servers, no GUI).
//! - **connect**: require the running app; fail otherwise.
//!
//! stdout carries MCP JSON-RPC only; all logs go to stderr.

use crate::discovery::{app_data_dir, pid_alive, read_discovery, Discovery};
use crate::server::PortLabMcp;
use crate::{McpActivity, VERSION};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities, ClientConfig,
    ContentBlock, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig,
};
use rmcp::service::{RequestContext, RunningService, ServiceError};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{ErrorData, RoleClient, RoleServer, ServerHandler, ServiceExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StdioMode {
    /// Proxy to the running app if possible, else headless.
    #[default]
    Auto,
    /// Always run an in-process engine.
    Headless,
    /// Require the running app.
    Connect,
}

#[derive(Debug, Clone, Default)]
pub struct StdioOptions {
    pub mode: StdioMode,
    /// App data dir; default [`app_data_dir`].
    pub data_dir: Option<PathBuf>,
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Serves MCP on stdin/stdout until the client disconnects.
pub async fn run_stdio(opts: StdioOptions) -> Result<(), BoxError> {
    let dir = match opts.data_dir.clone().or_else(app_data_dir) {
        Some(d) => d,
        None => return Err("cannot determine the PortLab data directory".into()),
    };
    if opts.mode != StdioMode::Headless {
        match connect_app(&dir).await {
            Ok(upstream) => {
                tracing::info!(url = %upstream.discovery.url, "proxying MCP to the running PortLab app");
                let proxy = Proxy::new(dir, upstream);
                let service = proxy.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                return Ok(());
            }
            Err(e) if opts.mode == StdioMode::Connect => {
                return Err(format!(
                    "cannot connect to the PortLab app: {e}. Start PortLab and enable Settings → AI control (MCP)."
                )
                .into());
            }
            Err(e) => tracing::info!("PortLab app not available ({e}); running headless"),
        }
    }
    run_headless(&dir).await
}

async fn run_headless(dir: &Path) -> Result<(), BoxError> {
    std::fs::create_dir_all(dir)?;
    // Startup sessions belong to the app: a headless server must not grab their ports.
    let engine = portlab_core::Engine::with_options(
        dir.to_path_buf(),
        portlab_core::EngineOptions {
            open_startup_sessions: false,
        },
    )?;
    let activity: crate::ActivityFn = Arc::new(|a: McpActivity| {
        tracing::info!(tool = %a.tool, ok = a.ok, "{}", a.summary);
    });
    let server = PortLabMcp::new(engine.clone(), Some(activity)).with_mode("headless");
    let service = server.serve(rmcp::transport::stdio()).await?;
    let res = service.waiting().await;
    let _ = tokio::time::timeout(Duration::from_secs(3), engine.shutdown()).await;
    res?;
    Ok(())
}

struct Upstream {
    discovery: Discovery,
    client: RunningService<RoleClient, ClientConfig>,
}

fn client_info() -> ClientConfig {
    ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("portlab-mcp-proxy", VERSION),
    )
}

/// Finds the running app through its discovery file and completes the MCP handshake.
async fn connect_app(dir: &Path) -> Result<Upstream, String> {
    let d = read_discovery(dir).ok_or_else(|| {
        format!(
            "no {} in {} (app not running or AI control off)",
            crate::DISCOVERY_FILE,
            dir.display()
        )
    })?;
    if !pid_alive(d.pid) {
        return Err(format!("stale discovery file (process {} is gone)", d.pid));
    }
    if d.version != VERSION {
        tracing::warn!(app = %d.version, cli = VERSION, "PortLab app and CLI versions differ");
    }
    crate::ensure_tls_provider();
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(d.url.clone()).auth_header(d.token.clone()),
    );
    let client = tokio::time::timeout(CONNECT_TIMEOUT, client_info().serve(transport))
        .await
        .map_err(|_| format!("{} did not answer", d.url))?
        .map_err(|e| format!("{}: {e}", d.url))?;
    Ok(Upstream {
        discovery: d,
        client,
    })
}

/// stdio server that forwards tools/list and tools/call to the app.
#[derive(Clone)]
struct Proxy {
    inner: Arc<ProxyInner>,
}

struct ProxyInner {
    dir: PathBuf,
    info: ServerConfig,
    upstream: Mutex<Option<Upstream>>,
}

impl Proxy {
    fn new(dir: PathBuf, upstream: Upstream) -> Self {
        let peer_info = upstream.client.peer_info();
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        let mut server = Implementation::new("portlab", VERSION);
        server.title = Some("PortLab".into());
        if let Some(pi) = &peer_info {
            if let Some(si) = &pi.server_info {
                server = si.clone();
            }
            info.instructions = pi.instructions.clone();
        }
        if info.instructions.is_none() {
            info.instructions = Some(crate::INSTRUCTIONS.to_string());
        }
        info = info.with_server_info(server);
        Self {
            inner: Arc::new(ProxyInner {
                dir,
                info,
                upstream: Mutex::new(Some(upstream)),
            }),
        }
    }

    async fn peer(&self, reconnect: bool) -> Result<rmcp::Peer<RoleClient>, String> {
        let mut slot = self.inner.upstream.lock().await;
        if reconnect {
            if let Some(old) = slot.take() {
                let _ = old.client.cancel().await;
            }
        }
        if slot.is_none() {
            *slot = Some(connect_app(&self.inner.dir).await?);
        }
        Ok(slot.as_ref().expect("connected").client.peer().clone())
    }

    /// Runs `f` against the app, reconnecting once if the connection was lost
    /// (e.g. the app restarted or AI control was toggled).
    async fn forward<T, F, Fut>(&self, f: F) -> Result<T, ProxyError>
    where
        F: Fn(rmcp::Peer<RoleClient>) -> Fut,
        Fut: std::future::Future<Output = Result<T, ServiceError>>,
    {
        let peer = self.peer(false).await.map_err(ProxyError::Unavailable)?;
        match f(peer).await {
            Ok(v) => Ok(v),
            Err(ServiceError::McpError(e)) => Err(ProxyError::Mcp(e)),
            Err(first) => {
                tracing::warn!("PortLab app connection failed ({first}); reconnecting");
                let peer = self.peer(true).await.map_err(|e| {
                    ProxyError::Unavailable(format!("{first}; reconnect failed: {e}"))
                })?;
                f(peer).await.map_err(|e| match e {
                    ServiceError::McpError(e) => ProxyError::Mcp(e),
                    other => ProxyError::Unavailable(other.to_string()),
                })
            }
        }
    }
}

enum ProxyError {
    Mcp(ErrorData),
    Unavailable(String),
}

impl ServerHandler for Proxy {
    fn get_info(&self) -> ServerConfig {
        self.inner.info.clone()
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.forward(|peer| {
            let request = request.clone();
            async move { peer.list_tools(request).await }
        })
        .await
        .map_err(|e| match e {
            ProxyError::Mcp(e) => e,
            ProxyError::Unavailable(m) => {
                ErrorData::internal_error(format!("PortLab app is not reachable: {m}"), None)
            }
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let res = self
            .forward(|peer| {
                let request = request.clone();
                async move { peer.call_tool_once(request).await }
            })
            .await;
        match res {
            Ok(r) => Ok(r),
            Err(ProxyError::Mcp(e)) => Err(e),
            Err(ProxyError::Unavailable(m)) => {
                Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "Error [unavailable]: the PortLab app is not reachable ({m}). \
                     Make sure PortLab is running with Settings → AI control enabled."
                ))])
                .into())
            }
        }
    }
}
