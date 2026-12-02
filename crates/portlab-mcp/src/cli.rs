//! Command line entry shared by `portlab-mcp` and `portlab mcp`.

use crate::stdio::{run_stdio, StdioMode, StdioOptions};
use crate::VERSION;
use std::path::PathBuf;
use std::time::Duration;

const HELP: &str = "\
PortLab MCP server (stdio) — lets AI assistants operate PortLab.

USAGE:
    portlab mcp [OPTIONS]
    portlab-mcp [OPTIONS]

OPTIONS:
    --headless          Always run PortLab's engine inside this process (no GUI needed)
    --connect           Require the running PortLab app (fail if it is not running)
    --data-dir <PATH>   PortLab data directory (default: the app's; env PORTLAB_DATA_DIR)
    -V, --version       Print version
    -h, --help          Print this help

Default (auto): drive the running PortLab app if AI control is enabled in it,
otherwise run headless. Logs go to stderr (RUST_LOG=debug for more).
Docs: https://github.com/trungdoanhong/PortLab/blob/main/docs/mcp.md";

/// Parses `args` (without the program name; a leading `mcp` is ignored), runs the
/// stdio server and returns the process exit code.
pub fn cli_main<I: IntoIterator<Item = String>>(args: I) -> i32 {
    let mut opts = StdioOptions::default();
    let mut it = args.into_iter().peekable();
    if it.peek().map(String::as_str) == Some("mcp") {
        it.next();
    }
    while let Some(a) = it.next() {
        match a.as_str() {
            "--headless" => opts.mode = StdioMode::Headless,
            "--connect" => opts.mode = StdioMode::Connect,
            "--data-dir" => match it.next() {
                Some(p) => opts.data_dir = Some(PathBuf::from(p)),
                None => return usage_error("--data-dir needs a path"),
            },
            s if s.starts_with("--data-dir=") => {
                opts.data_dir = Some(PathBuf::from(&s["--data-dir=".len()..]));
            }
            "-V" | "--version" => {
                println!("portlab-mcp {VERSION}");
                return 0;
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return 0;
            }
            other => return usage_error(&format!("unknown argument \"{other}\"")),
        }
    }

    init_logging();
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("portlab-mcp")
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("portlab mcp: cannot start runtime: {e}");
            return 1;
        }
    };
    let code = match rt.block_on(run_stdio(opts)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("portlab mcp: {e}");
            1
        }
    };
    // tokio's stdin reader is a blocking thread that cannot be interrupted.
    rt.shutdown_timeout(Duration::from_millis(500));
    code
}

fn usage_error(msg: &str) -> i32 {
    eprintln!("portlab mcp: {msg}\n\n{HELP}");
    2
}

/// stderr only: stdout is the MCP channel.
fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}
