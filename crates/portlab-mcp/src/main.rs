//! `portlab-mcp`: standalone stdio MCP server (same as `portlab mcp`).

fn main() {
    std::process::exit(portlab_mcp::cli_main(std::env::args().skip(1)));
}
