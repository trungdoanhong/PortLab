//! Startup sessions: saved in `startup.json`, opened by a new Engine, linked to live
//! sessions through `SessionInfo.startup_id`.

use portlab_core::*;
use std::time::Duration;
use tokio::time::Instant;

const WAIT: Duration = Duration::from_secs(20);

fn tcp_server_cfg(name: &str) -> SessionConfig {
    SessionConfig {
        name: Some(name.into()),
        transport: TransportConfig::TcpServer(TcpServerConfig {
            bind: "127.0.0.1".into(),
            port: 0,
            max_clients: 1,
        }),
        framing: Framing::None,
    }
}

fn entry(id: &str, config: SessionConfig, enabled: bool) -> StartupSession {
    StartupSession {
        id: id.into(),
        config,
        enabled,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn startup_entries_open_on_engine_start_and_link() {
    let dir = tempfile::tempdir().unwrap();
    {
        // This engine only edits the entries (it would otherwise open them too).
        let eng = Engine::with_options(
            dir.path().to_path_buf(),
            EngineOptions {
                open_startup_sessions: false,
            },
        )
        .unwrap();
        assert!(eng.list_startup_sessions().is_empty());
        eng.save_startup_session(entry("a", tcp_server_cfg("Auto A"), true), None)
            .unwrap();
        eng.save_startup_session(entry("b", tcp_server_cfg("Auto B"), false), None)
            .unwrap();
        // A serial entry whose port does not exist: reported, retried in the background.
        let missing = SessionConfig {
            name: Some("Missing".into()),
            transport: TransportConfig::Serial(SerialConfig {
                port: "/dev/portlab-test-missing".into(),
                baud: 9600,
                data_bits: 8,
                parity: Parity::None,
                stop_bits: 1,
                flow: FlowControl::None,
                dtr: None,
                rts: None,
            }),
            framing: Framing::None,
        };
        eng.save_startup_session(entry("c", missing, true), None)
            .unwrap();
        // Replacing keeps the order.
        eng.save_startup_session(entry("a", tcp_server_cfg("Auto A2"), true), None)
            .unwrap();
        let ids: Vec<String> = eng
            .list_startup_sessions()
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(dir.path().join("startup.json").exists());

        // Invalid entries are refused; linking needs a live session.
        assert_eq!(
            eng.save_startup_session(entry(" ", tcp_server_cfg("x"), true), None)
                .unwrap_err()
                .code,
            ErrorCode::InvalidInput
        );
        assert_eq!(
            eng.save_startup_session(entry("d", tcp_server_cfg("x"), true), Some(999))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );

        // Linking a live session, then re-linking the same entry to another one.
        let s1 = eng.open_session(tcp_server_cfg("live 1")).await.unwrap();
        let s2 = eng.open_session(tcp_server_cfg("live 2")).await.unwrap();
        eng.save_startup_session(entry("b", tcp_server_cfg("Auto B"), false), Some(s1))
            .unwrap();
        assert_eq!(
            eng.sessions.info(s1).unwrap().startup_id.as_deref(),
            Some("b")
        );
        eng.save_startup_session(entry("b", tcp_server_cfg("Auto B"), false), Some(s2))
            .unwrap();
        assert_eq!(eng.sessions.info(s1).unwrap().startup_id, None);
        assert_eq!(
            eng.sessions.info(s2).unwrap().startup_id.as_deref(),
            Some("b")
        );
        eng.shutdown().await;
    }

    // A new engine opens the enabled entries by itself.
    let eng = Engine::new(dir.path().to_path_buf()).unwrap();
    let mut rx = eng.subscribe();
    let deadline = Instant::now() + WAIT;
    let opened = loop {
        let list = eng.list_sessions();
        if let Some(s) = list.iter().find(|s| s.startup_id.as_deref() == Some("a")) {
            break s.clone();
        }
        assert!(
            Instant::now() < deadline,
            "startup session not opened: {list:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(opened.name, "Auto A2");
    // The missing serial port is reported without a session.
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Ok(Event::Error {
                session: None,
                message,
                ..
            })) if message.starts_with("Startup \"Missing\"") => break,
            Ok(_) => {}
            Err(_) => panic!("no startup error event"),
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let list = eng.list_sessions();
    assert_eq!(list.len(), 1, "only the enabled, openable entry: {list:?}");

    // Removing the entry unlinks the live session, which stays open.
    eng.remove_startup_session("a").unwrap();
    eng.remove_startup_session("does-not-exist").unwrap();
    assert_eq!(eng.sessions.info(opened.id).unwrap().startup_id, None);
    let ids: Vec<String> = eng
        .list_startup_sessions()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(ids, ["b", "c"]);
    eng.shutdown().await;
}
