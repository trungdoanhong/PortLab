//! End-to-end: auto-responses, bridges and scripts over real TCP loopback sessions.

use portlab_core::features::{AutoResponder, Bridges, ScriptRunner};
use portlab_core::session::SessionManager;
use portlab_core::*;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::Receiver;

const WAIT: Duration = Duration::from_secs(5);

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Next event matching `pred` within `timeout`.
async fn wait_for(
    rx: &mut Receiver<Event>,
    timeout: Duration,
    mut pred: impl FnMut(&Event) -> bool,
) -> Option<Event> {
    tokio::time::timeout(timeout, async {
        loop {
            match rx.recv().await {
                Ok(ev) if pred(&ev) => return Some(ev),
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

fn is_rx(ev: &Event, session: SessionId, data: &[u8]) -> bool {
    matches!(ev, Event::Frame(f) if f.session == session && f.dir == Direction::Rx && f.data == data)
}

struct Env {
    bus: Bus,
    sessions: Arc<SessionManager>,
}

impl Env {
    fn new() -> Self {
        let bus = Bus::new();
        let sessions = SessionManager::new(bus.clone(), 10_000);
        Self { bus, sessions }
    }

    /// Opens a TCP server + a client connected to it; returns (server, client).
    async fn pair(&self, name: &str) -> (SessionId, SessionId) {
        let mut rx = self.bus.subscribe();
        let port = free_port();
        let server = self
            .sessions
            .open(SessionConfig {
                name: Some(format!("{name}-server")),
                transport: TransportConfig::TcpServer(TcpServerConfig {
                    bind: "127.0.0.1".into(),
                    port,
                    max_clients: 4,
                }),
                framing: Framing::Timeout { ms: 10 },
            })
            .await
            .expect("open server");
        let client = self
            .sessions
            .open(SessionConfig {
                name: Some(format!("{name}-client")),
                transport: TransportConfig::TcpClient(TcpClientConfig {
                    host: "127.0.0.1".into(),
                    port,
                    auto_reconnect: false,
                    reconnect_interval_ms: 500,
                    connect_timeout_ms: 2000,
                }),
                framing: Framing::Timeout { ms: 10 },
            })
            .await
            .expect("open client");
        let mut client_up = false;
        let mut peer_up = false;
        wait_for(&mut rx, WAIT, |ev| {
            match ev {
                Event::State {
                    session,
                    state: SessionState::Connected,
                    ..
                } if *session == client => client_up = true,
                Event::PeerConnected { session, .. } if *session == server => peer_up = true,
                _ => {}
            }
            client_up && peer_up
        })
        .await
        .expect("client connected to server");
        (server, client)
    }
}

fn rule(id: &str, pattern: &str, kind: MatchKind, response: &str) -> AutoResponseRule {
    AutoResponseRule {
        id: id.into(),
        enabled: true,
        name: id.into(),
        session: None,
        pattern: pattern.into(),
        kind,
        response: Payload {
            data: response.into(),
            ..Default::default()
        },
        delay_ms: 0,
        use_captures: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auto_response_ping_pong() {
    let env = Env::new();
    let auto = AutoResponder::spawn(env.bus.clone(), env.sessions.clone());
    let (server, client) = env.pair("auto").await;

    let mut ping = rule("ping", "PING", MatchKind::Text, "PONG");
    ping.session = Some(server);
    let mut caps = rule("get", r"GET (\w+)", MatchKind::Regex, "VAL $1");
    caps.use_captures = true;
    caps.session = Some(server);
    caps.delay_ms = 50;
    auto.set_rules(vec![ping, caps]).unwrap();
    assert_eq!(auto.rules().len(), 2);

    // Invalid pattern: rejected, previous rules kept.
    assert!(auto
        .set_rules(vec![rule("bad", "(unclosed", MatchKind::Regex, "x")])
        .is_err());
    assert_eq!(auto.rules().len(), 2);

    let mut rx = env.bus.subscribe();
    env.sessions
        .send_bytes(client, b"PING".to_vec(), Target::All)
        .await
        .unwrap();
    let mut fired = false;
    let mut pong = false;
    wait_for(&mut rx, WAIT, |ev| {
        if matches!(ev, Event::RuleFired { rule_id, session } if rule_id == "ping" && *session == server) {
            fired = true;
        }
        if is_rx(ev, client, b"PONG") {
            pong = true;
        }
        fired && pong
    })
    .await
    .expect("PONG received and RuleFired emitted");

    env.sessions
        .send_bytes(client, b"GET temp".to_vec(), Target::All)
        .await
        .unwrap();
    wait_for(&mut rx, WAIT, |ev| is_rx(ev, client, b"VAL temp"))
        .await
        .expect("capture expansion");

    // The rule is scoped to the server: the client never answers.
    env.sessions
        .send_bytes(server, b"PING".to_vec(), Target::All)
        .await
        .unwrap();
    assert!(wait_for(&mut rx, Duration::from_millis(300), |ev| is_rx(
        ev, server, b"PONG"
    ))
    .await
    .is_none());
    env.sessions.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bridge_forwards_both_ways_and_stops_on_close() {
    let env = Env::new();
    let bridges = Bridges::spawn(env.bus.clone(), env.sessions.clone());
    let (s1, c1) = env.pair("b1").await;
    let (s2, c2) = env.pair("b2").await;

    assert!(bridges
        .start(BridgeConfig {
            a: c1,
            b: c1,
            bidirectional: true
        })
        .is_err());
    assert!(bridges
        .start(BridgeConfig {
            a: c1,
            b: 9999,
            bidirectional: true
        })
        .is_err());

    let id = bridges
        .start(BridgeConfig {
            a: c1,
            b: c2,
            bidirectional: true,
        })
        .unwrap();
    // Same direction twice is refused.
    assert!(bridges
        .start(BridgeConfig {
            a: c2,
            b: c1,
            bidirectional: false
        })
        .is_err());

    let mut rx = env.bus.subscribe();
    // s1 → c1 ═bridge═▶ c2 → s2
    env.sessions
        .send_bytes(s1, b"hello".to_vec(), Target::All)
        .await
        .unwrap();
    wait_for(&mut rx, WAIT, |ev| is_rx(ev, s2, b"hello"))
        .await
        .expect("a → b forwarded");
    // s2 → c2 ═bridge═▶ c1 → s1
    env.sessions
        .send_bytes(s2, b"back".to_vec(), Target::All)
        .await
        .unwrap();
    wait_for(&mut rx, WAIT, |ev| is_rx(ev, s1, b"back"))
        .await
        .expect("b → a forwarded");

    let info = bridges.list();
    assert_eq!(info.len(), 1);
    assert_eq!(info[0].id, id);
    assert_eq!(info[0].bytes_a_to_b, 5);
    assert_eq!(info[0].bytes_b_to_a, 4);

    env.sessions.close(c2).await.unwrap();
    let ev = wait_for(&mut rx, WAIT, |ev| {
        matches!(ev, Event::BridgeStopped { .. })
    })
    .await
    .expect("BridgeStopped");
    match ev {
        Event::BridgeStopped { id: got, reason } => {
            assert_eq!(got, id);
            assert!(reason.contains("closed"), "{reason}");
        }
        _ => unreachable!(),
    }
    assert!(bridges.list().is_empty());
    assert!(bridges.stop(id).is_err());

    // Manual stop.
    let (_s3, c3) = env.pair("b3").await;
    let id2 = bridges
        .start(BridgeConfig {
            a: c1,
            b: c3,
            bidirectional: false,
        })
        .unwrap();
    bridges.stop(id2).unwrap();
    let ev = wait_for(
        &mut rx,
        WAIT,
        |ev| matches!(ev, Event::BridgeStopped { id, .. } if *id == id2),
    )
    .await;
    assert!(ev.is_some());
    assert!(bridges.list().is_empty());
    env.sessions.close_all().await;
}

/// Runs a script and returns (result, log lines).
async fn run_script(
    runner: &ScriptRunner,
    bus: &Bus,
    req: ScriptRequest,
    timeout: Duration,
) -> (ScriptResult, Vec<(LogLevel, String)>) {
    let mut rx = bus.subscribe();
    let id = runner.run(req).unwrap();
    let mut logs = Vec::new();
    let done = wait_for(&mut rx, timeout, |ev| match ev {
        Event::ScriptLog {
            run_id,
            level,
            message,
        } if *run_id == id => {
            logs.push((*level, message.clone()));
            false
        }
        Event::ScriptDone { result } => result.run_id == id,
        _ => false,
    })
    .await
    .expect("ScriptDone");
    match done {
        Event::ScriptDone { result } => (result, logs),
        _ => unreachable!(),
    }
}

fn script(code: &str) -> ScriptRequest {
    ScriptRequest {
        code: code.into(),
        session: None,
        name: Some("test.js".into()),
        timeout_ms: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn script_send_wait_expect() {
    let env = Env::new();
    let runner = ScriptRunner::spawn(env.bus.clone(), env.sessions.clone());
    let (server, client) = env.pair("script").await;
    let code = format!(
        r#"
const S = {server};
const n = send("PING");
expect(n === 4, "4 bytes written");
const got = waitFor("PING", {{ session: S, timeout: 3000 }});
expect(got === "PING", "server got PING");
send("PONG", {{ session: S }});
const r = waitFor("P.NG", {{ kind: "regex", timeout: 3000 }});
expect(r === "PONG", "client got PONG");
sendHex("01 02", {{ checksum: "xor8", session: S }});
const b = waitFor("01 02 03", {{ kind: "hex", bytes: true }});
expect(JSON.stringify(b) === "[1,2,3]", "binary reply " + JSON.stringify(b));
expect(sessions().length === 2, "two sessions");
expect(hex("AT") === "41 54" && hex([1, 255]) === "01 FF", "hex helper");
expect(ascii([79, 75]) === "OK", "ascii helper");
let threw = false;
try {{ waitFor("never", 100); }} catch (e) {{ threw = /timeout/.test(e.message); }}
expect(threw, "waitFor throws on timeout");
expect(read({{ timeout: 50 }}) === null, "read returns null");
log("objects:", {{ a: 1 }}, [1, 2], null);
expect(false, "deliberate failure");
"#
    );
    let mut req = script(&code);
    req.session = Some(client);
    let (res, logs) = run_script(&runner, &env.bus, req, Duration::from_secs(15)).await;
    assert_eq!(res.error, None, "{logs:#?}");
    assert_eq!(res.passed, 9, "{logs:#?}");
    assert_eq!(res.failed, 1);
    assert!(!res.ok, "a failed expect() makes the run not ok");
    assert!(logs
        .iter()
        .any(|(l, m)| *l == LogLevel::Info && m == "objects: {\"a\":1} [1,2] null"));
    assert!(logs
        .iter()
        .any(|(l, m)| *l == LogLevel::Error && m.contains("deliberate failure")));
    assert!(runner.running().is_empty());
    env.sessions.close_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn script_errors_and_limits() {
    let env = Env::new();
    let runner = ScriptRunner::spawn(env.bus.clone(), env.sessions.clone());
    let t = Duration::from_secs(10);

    let (res, _) = run_script(
        &runner,
        &env.bus,
        script("log('a');\nthrow new Error('boom');"),
        t,
    )
    .await;
    assert!(!res.ok);
    let e = res.error.unwrap();
    assert!(e.contains("boom") && e.contains("line 2"), "{e}");

    let (res, _) = run_script(&runner, &env.bus, script("let x = ;"), t).await;
    let e = res.error.unwrap();
    assert!(e.contains("SyntaxError") && e.contains("line 1"), "{e}");

    let (res, _) = run_script(&runner, &env.bus, script("throw 'plain';"), t).await;
    assert!(res.error.unwrap().contains("plain"));

    let (res, _) = run_script(&runner, &env.bus, script("send('x');"), t).await;
    assert!(res.error.unwrap().contains("no session"));

    let (res, _) = run_script(&runner, &env.bus, script("send('x', { bogus: 1 });"), t).await;
    assert!(res.error.unwrap().contains("bogus"));

    // Top-level await and sloppy-mode globals work.
    let (res, _) = run_script(
        &runner,
        &env.bus,
        script("await sleep(10);\ny = 2;\nexpect(y === 2, 'ok');"),
        t,
    )
    .await;
    assert!(res.ok, "{res:?}");
    assert_eq!(res.passed, 1);

    // Timeout.
    let mut req = script("while (true) {}");
    req.timeout_ms = Some(300);
    let (res, _) = run_script(&runner, &env.bus, req, t).await;
    assert!(res.error.unwrap().contains("timeout"));

    // Memory limit: fails cleanly.
    let (res, _) = run_script(
        &runner,
        &env.bus,
        script("const a = []; while (true) a.push(new Array(100000).fill(1.5));"),
        Duration::from_secs(30),
    )
    .await;
    assert!(!res.ok);
    assert!(res.error.is_some());

    // Deep recursion: RangeError, no crash.
    let (res, _) = run_script(
        &runner,
        &env.bus,
        script("function f(n) { return f(n + 1) + 1; }\nf(0);"),
        t,
    )
    .await;
    assert!(
        res.error.unwrap().contains("stack"),
        "stack overflow reported"
    );

    // Log flood is throttled.
    let (res, logs) = run_script(
        &runner,
        &env.bus,
        script("for (let i = 0; i < 5000; i++) log(i);"),
        t,
    )
    .await;
    assert!(res.ok);
    assert!(logs.len() <= 1001, "{}", logs.len());
    assert!(logs.iter().any(|(_, m)| m.contains("throttled")));

    assert_eq!(runner.stop(424242).unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn script_stop_interrupts() {
    let env = Env::new();
    let runner = ScriptRunner::spawn(env.bus.clone(), env.sessions.clone());
    for code in [
        "while (true) {}",
        "while (true) { try { sleep(1000); } catch (e) {} }",
        "while (true) { try { waitFor('never', 60000); } catch (e) {} }",
    ] {
        let mut rx = env.bus.subscribe();
        let started = std::time::Instant::now();
        let id = runner.run(script(code)).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(runner.running(), vec![id]);
        runner.stop(id).unwrap();
        let ev = wait_for(
            &mut rx,
            Duration::from_secs(3),
            |ev| matches!(ev, Event::ScriptDone { result } if result.run_id == id),
        )
        .await
        .unwrap_or_else(|| panic!("'{code}' did not stop"));
        let Event::ScriptDone { result } = ev else {
            unreachable!()
        };
        assert!(!result.ok);
        assert_eq!(result.error.as_deref(), Some("stopped"), "{code}");
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(runner.running().is_empty());
    }
}
