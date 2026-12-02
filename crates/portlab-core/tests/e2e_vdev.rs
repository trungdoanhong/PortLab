//! Manual end-to-end test against a real (virtual) device started with `vdev`.
//!
//!   vdev pty --mode at            # prints e.g. "PORT /dev/ttys002"
//!   VDEV_PORT=/dev/ttys002 cargo test -p portlab-core --test e2e_vdev -- --ignored --nocapture
//!
//! Exercises the same Engine API the Tauri commands call: open a serial session,
//! send AT commands with CRLF, receive framed replies, auto-response, a JS script,
//! log query and export, close.

use portlab_core::*;
use std::time::Duration;
use tokio::time::timeout;

async fn wait_rx(rx: &mut tokio::sync::broadcast::Receiver<Event>, needle: &str) -> String {
    let deadline = Duration::from_secs(5);
    timeout(deadline, async {
        loop {
            if let Ok(Event::Frame(f)) = rx.recv().await {
                let text = String::from_utf8_lossy(&f.data).to_string();
                if f.dir == Direction::Rx && text.contains(needle) {
                    return text;
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no RX frame containing {needle:?} within 5 s"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a running `vdev pty --mode at`; set VDEV_PORT"]
async fn at_modem_end_to_end() {
    let port = std::env::var("VDEV_PORT").expect("set VDEV_PORT to the path printed by vdev");
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(dir.path().to_path_buf()).unwrap();
    let mut rx = engine.subscribe();

    let id = engine
        .open_session(SessionConfig {
            name: Some("vdev".into()),
            transport: TransportConfig::Serial(SerialConfig {
                port: port.clone(),
                baud: 115200,
                data_bits: 8,
                parity: Parity::None,
                stop_bits: 1,
                flow: FlowControl::None,
                dtr: None,
                rts: None,
            }),
            framing: Framing::Delimiter {
                delimiter: b"\r\n".to_vec(),
                include: true,
                timeout_ms: Some(50),
            },
        })
        .await
        .expect("open serial session");
    println!("opened {port} as session {id}");

    let send = |data: &str| SendRequest {
        session: id,
        payload: Payload {
            data: data.into(),
            format: DataFormat::Ascii,
            checksum: Checksum::None,
            line_ending: LineEnding::Crlf,
        },
        target: Target::All,
    };

    engine.send(send("AT")).await.unwrap();
    println!("AT      -> {:?}", wait_rx(&mut rx, "OK").await);
    engine.send(send("AT+GMR")).await.unwrap();
    println!("AT+GMR  -> {:?}", wait_rx(&mut rx, "version").await);
    engine.send(send("AT+BOGUS")).await.unwrap();
    println!("AT+BOGUS-> {:?}", wait_rx(&mut rx, "ERROR").await);

    // Script: send + waitFor + expect through the real port.
    let run = engine
        .run_script(ScriptRequest {
            code: r#"send("ATI", {lineEnding: "crlf"}); const r = waitFor("OK", 3000); expect(r.includes("OK"), "ATI answered");"#.into(),
            session: Some(id),
            name: Some("e2e.js".into()),
            timeout_ms: Some(10_000),
        })
        .unwrap();
    let result = timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(Event::ScriptDone { result }) = rx.recv().await {
                if result.run_id == run {
                    return result;
                }
            }
        }
    })
    .await
    .expect("script finished");
    println!(
        "script  -> ok={} passed={} failed={} err={:?}",
        result.ok, result.passed, result.failed, result.error
    );
    assert!(result.ok && result.passed == 1);

    let frames = engine
        .log_query(LogQuery {
            session: id,
            after_seq: None,
            before_seq: None,
            limit: 1000,
            filter: None,
        })
        .unwrap();
    println!("log has {} frames", frames.len());
    assert!(frames.len() >= 6);
    let out = dir.path().join("log.csv");
    let n = engine.log_export(id, &out, LogFormat::Csv).unwrap();
    println!(
        "exported {n} frames to CSV ({} bytes)",
        std::fs::metadata(&out).unwrap().len()
    );

    engine.close_session(id).await.unwrap();
    engine.shutdown().await;
}
