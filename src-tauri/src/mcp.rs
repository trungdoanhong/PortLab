//! Built-in MCP server ("AI control"): lets AI assistants operate PortLab.
//!
//! Off by default. When `settings.mcp_enabled`, an HTTP MCP endpoint runs on
//! `127.0.0.1:<settings.mcp_port>/mcp` with a bearer token stored in
//! `<data_dir>/mcp-token`, and `<data_dir>/mcp.json` tells `portlab mcp` (stdio)
//! where to find it. Every tool call is forwarded to the UI as `mcp://activity`.

use portlab_core::{Engine, Error};
use portlab_mcp::{Discovery, McpActivity, McpHttpHandle};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

pub const ACTIVITY_EVENT: &str = "mcp://activity";

/// Mirrors `McpClientSnippets` in `src/api/types.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpClientSnippets {
    pub claude_desktop: String,
    pub claude_code: String,
    pub http: String,
}

/// Mirrors `McpStatus` in `src/api/types.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    pub running: bool,
    pub url: Option<String>,
    pub port: u16,
    pub token: String,
    pub clients: usize,
    pub error: Option<String>,
    pub exe_path: String,
    pub snippets: McpClientSnippets,
}

#[derive(Default)]
struct Inner {
    handle: Option<McpHttpHandle>,
    error: Option<String>,
}

pub struct McpController {
    data_dir: PathBuf,
    inner: Mutex<Inner>,
}

impl McpController {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Starts or stops the server so it matches the saved settings.
    /// `restart` forces a restart of a running server (new token / port).
    pub async fn apply(&self, app: &AppHandle, engine: &Arc<Engine>, restart: bool) {
        let settings = engine.get_settings();
        let mut inner = self.inner.lock().await;
        let running_port = inner.handle.as_ref().map(|h| h.port());
        if !settings.mcp_enabled {
            self.stop_locked(&mut inner).await;
            inner.error = None;
            return;
        }
        if !restart && running_port == Some(settings.mcp_port) {
            return;
        }
        self.stop_locked(&mut inner).await;
        inner.error = None;
        let token = match portlab_mcp::load_or_create_token(&self.data_dir) {
            Ok(t) => t,
            Err(e) => {
                tracing::error!("MCP token: {e}");
                inner.error = Some(format!("cannot create the access token: {e}"));
                return;
            }
        };
        let emitter = app.clone();
        let activity: portlab_mcp::ActivityFn = Arc::new(move |a: McpActivity| {
            let _ = emitter.emit(ACTIVITY_EVENT, &a);
        });
        match portlab_mcp::serve_http(
            engine.clone(),
            settings.mcp_port,
            token.clone(),
            Some(activity),
        )
        .await
        {
            Ok(handle) => {
                let d = Discovery {
                    url: handle.url(),
                    token,
                    pid: std::process::id(),
                    version: app.package_info().version.to_string(),
                };
                if let Err(e) = portlab_mcp::write_discovery(&self.data_dir, &d) {
                    tracing::warn!("cannot write MCP discovery file: {e}");
                }
                tracing::info!(url = %d.url, "MCP server started");
                inner.handle = Some(handle);
            }
            Err(e) => {
                let msg = if e.kind() == std::io::ErrorKind::AddrInUse {
                    format!(
                        "port {} is already in use by another program",
                        settings.mcp_port
                    )
                } else {
                    format!(
                        "cannot start the MCP server on port {}: {e}",
                        settings.mcp_port
                    )
                };
                tracing::warn!("{msg}");
                inner.error = Some(msg);
            }
        }
    }

    async fn stop_locked(&self, inner: &mut Inner) {
        if let Some(h) = inner.handle.take() {
            h.shutdown().await;
            tracing::info!("MCP server stopped");
        }
        portlab_mcp::remove_discovery(&self.data_dir);
    }

    /// App exit: stop the server and remove the discovery file.
    pub async fn shutdown(&self) {
        let mut inner = self.inner.lock().await;
        self.stop_locked(&mut inner).await;
    }

    pub async fn status(&self, engine: &Engine) -> McpStatus {
        let settings = engine.get_settings();
        let inner = self.inner.lock().await;
        let (running, url, port, clients) = match &inner.handle {
            Some(h) => (true, Some(h.url()), h.port(), h.clients().await),
            None => (false, None, settings.mcp_port, 0),
        };
        let token = portlab_mcp::read_token(&self.data_dir).unwrap_or_default();
        let exe_path = exe_path();
        let http_url = url
            .clone()
            .unwrap_or_else(|| format!("http://127.0.0.1:{port}{}", portlab_mcp::MCP_PATH));
        McpStatus {
            enabled: settings.mcp_enabled,
            running,
            url,
            port,
            snippets: snippets(&exe_path, &http_url, &token),
            token,
            clients,
            error: inner.error.clone(),
            exe_path,
        }
    }

    pub async fn regenerate_token(&self) -> Result<(), Error> {
        portlab_mcp::regenerate_token(&self.data_dir)
            .map(|_| ())
            .map_err(|e| Error::other(format!("cannot write the access token: {e}")))
    }
}

/// The executable an MCP client should launch (`<exe> mcp`). On macOS this is the
/// binary inside the .app bundle.
fn exe_path() -> String {
    // An AppImage runs from a temporary mount; the stable path is the AppImage itself.
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return appimage.to_string_lossy().into_owned();
    }
    std::env::current_exe()
        .ok()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            // canonicalize() on Windows yields a verbatim path (\\?\C:\…) many tools dislike.
            s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
        })
        .unwrap_or_else(|| "portlab".into())
}

fn snippets(exe: &str, url: &str, token: &str) -> McpClientSnippets {
    let desktop = serde_json::json!({
        "mcpServers": { "portlab": { "command": exe, "args": ["mcp"] } }
    });
    let token = if token.is_empty() { "<token>" } else { token };
    McpClientSnippets {
        claude_desktop: serde_json::to_string_pretty(&desktop).unwrap_or_default(),
        claude_code: format!("claude mcp add portlab -- \"{exe}\" mcp"),
        http: format!(
            "claude mcp add --transport http portlab {url} --header \"Authorization: Bearer {token}\""
        ),
    }
}

/// Bounded stop used from the synchronous exit handler.
pub fn shutdown_blocking(ctl: &McpController) {
    let res = tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(3), ctl.shutdown()).await
    });
    if res.is_err() {
        tracing::warn!("MCP server shutdown timed out");
        portlab_mcp::remove_discovery(&ctl.data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_shapes() {
        let s = snippets(
            r"C:\Program Files\PortLab\portlab.exe",
            "http://127.0.0.1:47820/mcp",
            "abc",
        );
        let v: serde_json::Value = serde_json::from_str(&s.claude_desktop).unwrap();
        assert_eq!(
            v["mcpServers"]["portlab"]["command"],
            r"C:\Program Files\PortLab\portlab.exe"
        );
        assert_eq!(v["mcpServers"]["portlab"]["args"][0], "mcp");
        assert_eq!(
            s.claude_code,
            r#"claude mcp add portlab -- "C:\Program Files\PortLab\portlab.exe" mcp"#
        );
        assert!(s
            .http
            .contains("--transport http portlab http://127.0.0.1:47820/mcp"));
        assert!(s.http.ends_with("\"Authorization: Bearer abc\""));
        let s = snippets("/x", "http://127.0.0.1:1/mcp", "");
        assert!(s.http.contains("Bearer <token>"));
    }

    #[test]
    fn status_serializes_like_the_ts_contract() {
        let st = McpStatus {
            enabled: false,
            running: false,
            url: None,
            port: 47820,
            token: String::new(),
            clients: 0,
            error: None,
            exe_path: "/x".into(),
            snippets: snippets("/x", "u", ""),
        };
        let v = serde_json::to_value(&st).unwrap();
        for k in [
            "enabled", "running", "url", "port", "token", "clients", "error", "exePath", "snippets",
        ] {
            assert!(v.get(k).is_some(), "{k}");
        }
        for k in ["claudeDesktop", "claudeCode", "http"] {
            assert!(v["snippets"].get(k).is_some(), "{k}");
        }
        assert!(v["url"].is_null());
    }
}
