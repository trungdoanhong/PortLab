//! App data directory, access token and the discovery file that lets `portlab mcp`
//! find a running desktop app.
//!
//! Files (all inside the app data dir, the same directory the desktop app passes
//! to `Engine::new`):
//! - `mcp-token`: 64 hex chars, created when MCP is first enabled (0600 on unix).
//! - `mcp.json`: `{url, token, pid, version}`, present only while the app's MCP
//!   server is running (0600 on unix).

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Tauri bundle identifier (`src-tauri/tauri.conf.json`).
pub const APP_IDENTIFIER: &str = "io.github.portlab.desktop";
pub const DISCOVERY_FILE: &str = "mcp.json";
pub const TOKEN_FILE: &str = "mcp-token";
/// Overrides the app data dir (tests, portable setups).
pub const DATA_DIR_ENV: &str = "PORTLAB_DATA_DIR";

/// The directory Tauri's `app_config_dir()` returns for PortLab:
/// - macOS: `~/Library/Application Support/io.github.portlab.desktop`
/// - Windows: `%APPDATA%\io.github.portlab.desktop`
/// - Linux: `$XDG_CONFIG_HOME/io.github.portlab.desktop` (default `~/.config/…`)
///
/// `PORTLAB_DATA_DIR` overrides it.
pub fn app_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    dirs::config_dir().map(|d| d.join(APP_IDENTIFIER))
}

/// Written by the desktop app while its MCP server runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    pub url: String,
    pub token: String,
    pub pid: u32,
    pub version: String,
}

pub fn write_discovery(dir: &Path, d: &Discovery) -> io::Result<()> {
    let json = serde_json::to_string_pretty(d).map_err(io::Error::other)?;
    write_private(&dir.join(DISCOVERY_FILE), json.as_bytes())
}

pub fn read_discovery(dir: &Path) -> Option<Discovery> {
    let text = fs::read_to_string(dir.join(DISCOVERY_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Deletes the discovery file if it belongs to this process (or is unreadable).
pub fn remove_discovery(dir: &Path) {
    let path = dir.join(DISCOVERY_FILE);
    match read_discovery(dir) {
        Some(d) if d.pid != std::process::id() && pid_alive(d.pid) => {}
        _ => {
            let _ = fs::remove_file(path);
        }
    }
}

/// 32 random bytes as 64 lowercase hex chars.
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("OS random number generator unavailable");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The saved token, if any (empty / malformed files count as missing).
pub fn read_token(dir: &Path) -> Option<String> {
    let t = fs::read_to_string(dir.join(TOKEN_FILE)).ok()?;
    let t = t.trim();
    (t.len() >= 32 && t.chars().all(|c| c.is_ascii_alphanumeric())).then(|| t.to_string())
}

pub fn load_or_create_token(dir: &Path) -> io::Result<String> {
    match read_token(dir) {
        Some(t) => Ok(t),
        None => regenerate_token(dir),
    }
}

/// Replaces the token file with a fresh token.
pub fn regenerate_token(dir: &Path) -> io::Result<String> {
    let token = generate_token();
    write_private(&dir.join(TOKEN_FILE), token.as_bytes())?;
    Ok(token)
}

/// Atomic write (temp file + rename), readable by the owner only on unix.
fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        io::Write::write_all(&mut f, contents)?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Whether a process with this id exists.
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    pid_alive_os(pid)
}

#[cfg(unix)]
fn pid_alive_os(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 performs only the existence/permission check.
    let r = unsafe { libc::kill(pid, 0) };
    r == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(windows)]
fn pid_alive_os(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: plain Win32 calls; the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            // Access denied still means the process exists.
            return io::Error::last_os_error().raw_os_error() == Some(5);
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

#[cfg(not(any(unix, windows)))]
fn pid_alive_os(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_roundtrip_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_token(dir.path()).is_none());
        let t = load_or_create_token(dir.path()).unwrap();
        assert_eq!(t.len(), 64);
        assert_eq!(load_or_create_token(dir.path()).unwrap(), t);
        let t2 = regenerate_token(dir.path()).unwrap();
        assert_ne!(t, t2);
        assert_eq!(read_token(dir.path()).unwrap(), t2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join(TOKEN_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn discovery_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let d = Discovery {
            url: "http://127.0.0.1:1/mcp".into(),
            token: "x".into(),
            pid: std::process::id(),
            version: "1".into(),
        };
        write_discovery(dir.path(), &d).unwrap();
        assert_eq!(read_discovery(dir.path()), Some(d));
        remove_discovery(dir.path());
        assert!(read_discovery(dir.path()).is_none());
    }

    #[test]
    fn current_pid_is_alive() {
        assert!(pid_alive(std::process::id()));
        assert!(!pid_alive(0));
    }
}
