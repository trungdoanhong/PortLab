//! `vdev` — fake devices for testing PortLab without hardware.
//!
//! ```text
//! vdev pty --mode at                     # virtual serial port (macOS/Linux)
//! vdev tcp-server --port 5020 --mode modbus-tcp
//! vdev tcp-client --host 127.0.0.1 --port 7000 --mode nmea
//! vdev udp --port 9000 --mode echo
//! ```

mod at;
mod modbus;
mod net;
mod nmea;
#[cfg(unix)]
mod pty;
mod responder;
mod stream;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};

use responder::Mode;

#[derive(Parser)]
#[command(
    name = "vdev",
    version,
    about = "Virtual serial / TCP / UDP devices for testing PortLab",
    after_help = "Modes: echo, at (AT modem), modbus (Modbus RTU slave id 1), \
modbus-tcp (MBAP, network only), nmea (GPS, 1 Hz), stream (--rate bytes/s).\n\
Press Ctrl+C to stop."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Args, Clone, Copy)]
struct DeviceArgs {
    /// Device behaviour.
    #[arg(long, value_enum, default_value_t = Mode::Echo)]
    mode: Mode,
    /// Bytes per second for `--mode stream`.
    #[arg(long, default_value_t = 1000)]
    rate: u32,
    /// Print every received / sent chunk as hex on stderr.
    #[arg(short, long)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a virtual serial port (PTY pair) and print its path. macOS / Linux.
    Pty {
        #[command(flatten)]
        dev: DeviceArgs,
        /// Also create a stable symlink to the port, e.g. /tmp/ttyVDEV0.
        #[arg(long)]
        link: Option<PathBuf>,
    },
    /// Listen for TCP connections (use a PortLab "TCP client" session).
    TcpServer {
        #[command(flatten)]
        dev: DeviceArgs,
        #[arg(long)]
        port: u16,
        /// Address to bind; 0.0.0.0 exposes the device to your network.
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
    },
    /// Connect to a TCP server (use a PortLab "TCP server" session). Reconnects automatically.
    TcpClient {
        #[command(flatten)]
        dev: DeviceArgs,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long)]
        port: u16,
    },
    /// Answer UDP datagrams (use a PortLab "UDP" session).
    Udp {
        #[command(flatten)]
        dev: DeviceArgs,
        #[arg(long)]
        port: u16,
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// Where periodic output (nmea, stream) goes, e.g. 127.0.0.1:9001.
        /// Default: every peer that has sent us a datagram.
        #[arg(long)]
        remote: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Pty { dev, link } => run_pty(dev, link).await,
        Cmd::TcpServer { dev, port, bind } => {
            net::tcp_server(&bind, port, dev.mode, dev.rate, dev.verbose).await
        }
        Cmd::TcpClient { dev, host, port } => {
            net::tcp_client(&host, port, dev.mode, dev.rate, dev.verbose).await
        }
        Cmd::Udp {
            dev,
            port,
            bind,
            remote,
        } => net::udp(&bind, port, remote, dev.mode, dev.rate, dev.verbose).await,
    }
}

#[cfg(unix)]
async fn run_pty(dev: DeviceArgs, link: Option<PathBuf>) -> Result<()> {
    if dev.mode == Mode::ModbusTcp {
        eprintln!(
            "note: modbus-tcp uses MBAP framing; serial tools usually expect --mode modbus (RTU)"
        );
    }
    let port = pty::open()?;
    println!("vdev: {:?} device ready", dev.mode);
    println!("PORT {}", port.path);
    if let Some(l) = &link {
        pty::make_link(&port.path, l)?;
        println!("LINK {} -> {}", l.display(), port.path);
    }
    println!("      In PortLab, open this path as a serial port (type it in the port box");
    println!("      if it is not listed). Any baud rate works. Press Ctrl+C to stop.");

    let responder = responder::make(dev.mode, dev.rate);
    let verbose = dev.verbose;
    let worker =
        tokio::task::spawn_blocking(move || pty::serve(&port, responder, verbose, &|| false));
    let result = tokio::select! {
        r = worker => r.map_err(anyhow::Error::from).and_then(|r| r),
        _ = tokio::signal::ctrl_c() => Ok(()),
    };
    if let Some(l) = &link {
        let _ = std::fs::remove_file(l);
    }
    // The blocking worker never returns on its own; exit explicitly.
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => Err(e),
    }
}

#[cfg(not(unix))]
async fn run_pty(_dev: DeviceArgs, _link: Option<PathBuf>) -> Result<()> {
    eprintln!(
        "vdev pty is not available on Windows.\n\n\
Use a virtual null-modem pair instead:\n  \
1. Install com0com (https://sourceforge.net/projects/com0com/) — the signed 2.2.2.0 build.\n  \
2. In \"Setup for com0com\" create a pair, e.g. COM20 <-> COM21\n     \
(tick \"use Ports class\" so the ports show up in PortLab).\n  \
3. Open COM20 in PortLab and COM21 in a second PortLab tab or another terminal,\n     \
or point any test tool at COM21.\n\n\
For fake devices without drivers use the network modes, e.g.\n  \
vdev tcp-server --port 5020 --mode modbus-tcp\n  \
vdev tcp-server --port 7000 --mode at"
    );
    std::process::exit(2);
}
