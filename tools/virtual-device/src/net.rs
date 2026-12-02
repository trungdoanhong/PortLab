//! TCP server, TCP client and UDP fake devices.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::{Interval, MissedTickBehavior};

use crate::responder::{hex_preview, make, Mode, Responder};

const RETRY: Duration = Duration::from_secs(2);

fn ticker(dev: &dyn Responder) -> Option<Interval> {
    dev.tick_interval().map(|d| {
        let mut i = tokio::time::interval(d);
        i.set_missed_tick_behavior(MissedTickBehavior::Skip);
        i
    })
}

/// Resolves on the next tick, or never if the device has no periodic output.
async fn next_tick(t: &mut Option<Interval>) {
    match t {
        Some(i) => {
            i.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

/// Run one device over one TCP connection until it closes.
pub async fn serve_stream(
    stream: TcpStream,
    mode: Mode,
    rate: u32,
    verbose: bool,
    label: &str,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let (mut rd, mut wr) = stream.into_split();
    let mut dev = make(mode, rate);
    let mut tick = ticker(dev.as_ref());
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        tokio::select! {
            r = rd.read(&mut buf) => {
                let n = r?;
                if n == 0 {
                    return Ok(());
                }
                if verbose {
                    eprintln!("[{label}] RX {:>5} B  {}", n, hex_preview(&buf[..n]));
                }
                let out = dev.on_data(&buf[..n]);
                if !out.is_empty() {
                    if verbose {
                        eprintln!("[{label}] TX {:>5} B  {}", out.len(), hex_preview(&out));
                    }
                    wr.write_all(&out).await?;
                }
            }
            _ = next_tick(&mut tick) => {
                let out = dev.tick();
                if !out.is_empty() {
                    if verbose {
                        eprintln!("[{label}] TX {:>5} B  {}", out.len(), hex_preview(&out));
                    }
                    wr.write_all(&out).await?;
                }
            }
        }
    }
}

pub async fn tcp_server(bind: &str, port: u16, mode: Mode, rate: u32, verbose: bool) -> Result<()> {
    let listener = TcpListener::bind((bind, port))
        .await
        .with_context(|| format!("cannot listen on {bind}:{port}"))?;
    let local = listener.local_addr()?;
    println!("vdev: {mode:?} device listening on tcp://{local}");
    println!(
        "      In PortLab choose \"TCP client\" with host {} and port {}.",
        display_host(bind),
        local.port()
    );
    loop {
        let (stream, peer) = listener.accept().await?;
        println!("vdev: client connected {peer}");
        tokio::spawn(async move {
            let label = peer.to_string();
            match serve_stream(stream, mode, rate, verbose, &label).await {
                Ok(()) => println!("vdev: client disconnected {peer}"),
                Err(e) => println!("vdev: client {peer} dropped: {e}"),
            }
        });
    }
}

pub async fn tcp_client(host: &str, port: u16, mode: Mode, rate: u32, verbose: bool) -> Result<()> {
    println!(
        "vdev: {mode:?} device connecting to tcp://{host}:{port} (retry every {}s)",
        RETRY.as_secs()
    );
    println!("      In PortLab start a \"TCP server\" session on port {port} first.");
    loop {
        match TcpStream::connect((host, port)).await {
            Ok(stream) => {
                println!("vdev: connected to {host}:{port}");
                match serve_stream(stream, mode, rate, verbose, "server").await {
                    Ok(()) => println!("vdev: server closed the connection"),
                    Err(e) => println!("vdev: connection dropped: {e}"),
                }
            }
            Err(e) => {
                if verbose {
                    eprintln!("vdev: connect failed: {e}");
                }
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// One device shared by every UDP peer. Replies go to the sender of each
/// datagram; periodic output goes to `remote` if set, else to every peer seen.
pub async fn udp(
    bind: &str,
    port: u16,
    remote: Option<String>,
    mode: Mode,
    rate: u32,
    verbose: bool,
) -> Result<()> {
    let sock = UdpSocket::bind((bind, port))
        .await
        .with_context(|| format!("cannot bind udp {bind}:{port}"))?;
    let local = sock.local_addr()?;
    let remote: Option<SocketAddr> = match remote {
        Some(r) => Some(
            tokio::net::lookup_host(&r)
                .await
                .with_context(|| format!("cannot resolve {r}"))?
                .next()
                .with_context(|| format!("cannot resolve {r}"))?,
        ),
        None => None,
    };
    println!("vdev: {mode:?} device on udp://{local}");
    println!(
        "      In PortLab choose \"UDP\" with remote host {} and remote port {}.",
        display_host(bind),
        local.port()
    );
    if let Some(r) = remote {
        println!("      Periodic output goes to {r}.");
    }

    let mut dev = make(mode, rate);
    let mut tick = ticker(dev.as_ref());
    let mut peers: Vec<SocketAddr> = Vec::new();
    let mut buf = vec![0u8; 65_536];
    loop {
        tokio::select! {
            r = sock.recv_from(&mut buf) => {
                let (n, peer) = r?;
                if !peers.contains(&peer) {
                    println!("vdev: new peer {peer}");
                    peers.push(peer);
                }
                if verbose {
                    eprintln!("[{peer}] RX {:>5} B  {}", n, hex_preview(&buf[..n]));
                }
                let out = dev.on_data(&buf[..n]);
                if !out.is_empty() {
                    if verbose {
                        eprintln!("[{peer}] TX {:>5} B  {}", out.len(), hex_preview(&out));
                    }
                    let _ = sock.send_to(&out, peer).await;
                }
            }
            _ = next_tick(&mut tick) => {
                let out = dev.tick();
                if out.is_empty() {
                    continue;
                }
                let targets: Vec<SocketAddr> = match remote {
                    Some(r) => vec![r],
                    None => peers.clone(),
                };
                for t in targets {
                    // Keep datagrams well below typical MTU-safe sizes.
                    for chunk in out.chunks(1400) {
                        let _ = sock.send_to(chunk, t).await;
                    }
                }
            }
        }
    }
}

fn display_host(bind: &str) -> &str {
    match bind {
        "0.0.0.0" | "::" => "127.0.0.1",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tcp_echo_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            let _ = serve_stream(s, Mode::At, 1000, false, "t").await;
        });
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(b"AT\r\n").await.unwrap();
        let mut got = Vec::new();
        let mut b = [0u8; 64];
        while !got.ends_with(b"OK\r\n") {
            let n = tokio::time::timeout(Duration::from_secs(2), c.read(&mut b))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0);
            got.extend_from_slice(&b[..n]);
        }
        assert_eq!(got, b"\r\nOK\r\n");
    }
}
