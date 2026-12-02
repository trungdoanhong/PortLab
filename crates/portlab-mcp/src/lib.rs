//! PortLab MCP server: lets AI assistants (Claude, Cursor, VS Code…) operate PortLab
//! through the [Model Context Protocol](https://modelcontextprotocol.io).
//!
//! - [`PortLabMcp`]: the tool server. Every tool calls one [`portlab_core::Engine`] method.
//! - [`serve_http`]: streamable-HTTP endpoint used by the desktop app
//!   (`http://127.0.0.1:<port>/mcp`, bearer token, localhost only).
//! - [`run_stdio`] / [`cli_main`]: `portlab mcp` / `portlab-mcp` stdio server. In auto mode it
//!   proxies to the running desktop app (so the AI drives the visible window) and falls back
//!   to an in-process headless engine.
//!
//! See `docs/mcp.md` for the user documentation and the full tool reference.

mod cli;
pub mod discovery;
mod http;
mod params;
mod render;
mod server;
mod stdio;

pub use cli::cli_main;
pub use discovery::{
    app_data_dir, generate_token, load_or_create_token, read_discovery, read_token,
    regenerate_token, remove_discovery, write_discovery, Discovery, APP_IDENTIFIER, DISCOVERY_FILE,
    TOKEN_FILE,
};
pub use http::{serve_http, McpHttpHandle, MCP_PATH};
pub use server::{PortLabMcp, INSTRUCTIONS};
pub use stdio::{run_stdio, StdioMode, StdioOptions};

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// PortLab version (shared by the app and this crate through the workspace version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Installs rustls' ring provider as the process default if none is set. Call before
/// building any reqwest client (the stdio proxy does). Needed because workspace feature
/// unification can compile reqwest with rustls but without a provider.
pub fn ensure_tls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// One tool call, reported to the UI as the Tauri event `mcp://activity`.
/// Mirrors `McpActivity` in `src/api/types.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpActivity {
    /// µs since UNIX epoch.
    pub ts: u64,
    pub tool: String,
    pub ok: bool,
    /// Session the call acted on / created, if any.
    pub session: Option<u32>,
    /// One line, e.g. "send 6 B to #2" or the error message.
    pub summary: String,
}

/// Callback invoked once per tool call.
pub type ActivityFn = Arc<dyn Fn(McpActivity) + Send + Sync>;
