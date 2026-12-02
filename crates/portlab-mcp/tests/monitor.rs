//! Monitor tools over MCP (unix): open_serial_proxy on a PTY "device", then
//! send_and_wait injecting into each side with `peer`.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;
use std::ffi::{CStr, CString};
use std::os::fd::RawFd;
use std::time::Duration;

fn raw(fd: RawFd) {
    // SAFETY: valid fd and termios struct.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(fd, &mut t), 0);
        libc::cfmakeraw(&mut t);
        assert_eq!(libc::tcsetattr(fd, libc::TCSANOW, &t), 0);
    }
}

/// PTY pair: (master, slave, slave path).
fn pty() -> (RawFd, RawFd, String) {
    let (mut m, mut s) = (-1, -1);
    // SAFETY: openpty writes two fds; other args may be null.
    let rc = unsafe {
        libc::openpty(
            &mut m,
            &mut s,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0);
    // SAFETY: valid tty fd; buf is valid for its length.
    let path = unsafe {
        // ttyname_r, not ttyname: ttyname uses a static buffer (glibc), so two
        // threads creating PTYs at once can get each other's path.
        let mut buf = [0 as libc::c_char; 256];
        let rc = libc::ttyname_r(s, buf.as_mut_ptr(), buf.len());
        assert_eq!(rc, 0, "ttyname_r failed");
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    };
    raw(m);
    raw(s);
    (m, s, path)
}

/// Answers `reply` each time `trigger` has been read from `fd` (runs until the fd closes).
fn responder(fd: RawFd, trigger: &'static [u8], reply: &'static [u8]) {
    std::thread::spawn(move || {
        let mut seen = Vec::new();
        let mut buf = [0u8; 256];
        loop {
            // SAFETY: valid buffer.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            seen.extend_from_slice(&buf[..n as usize]);
            if let Some(pos) = seen.windows(trigger.len()).position(|w| w == trigger) {
                seen.drain(..pos + trigger.len());
                // SAFETY: valid buffer.
                unsafe { libc::write(fd, reply.as_ptr().cast(), reply.len()) };
            }
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn serial_proxy_tools_inject_into_each_side() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = connect(engine(dir.path())).await;
    let (master, slave, path) = pty();
    let vp = dir.path().join("vport").display().to_string();

    let s = call(
        &client,
        "open_serial_proxy",
        json!({"device_port": path, "baud": 9600, "virtual_port": vp, "framing": {"mode": "none"}}),
    )
    .await;
    // SAFETY: the session holds its own fd to the slave now.
    unsafe { libc::close(slave) };
    let id = s["id"].as_u64().unwrap();
    assert_eq!(s["type"], "serialProxy");
    assert_eq!(s["virtualPort"], json!(vp));
    assert_eq!(s["config"]["virtualPort"], json!(vp));
    assert_eq!(s["peers"], json!(["App", "Device"]));

    // The "device" answers PING with PONG; the "program" answers HELLO with ACK.
    responder(master, b"PING", b"PONG\r\n");
    let c = CString::new(vp.clone()).unwrap();
    // SAFETY: valid C string.
    let prog = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
    assert!(prog >= 0);
    raw(prog);
    responder(prog, b"HELLO", b"ACK\r\n");

    let r = call(
        &client,
        "send_and_wait",
        json!({"session": id, "data": "PING", "peer": "device", "expect": "PONG", "timeout_ms": 5000}),
    )
    .await;
    assert_eq!(r["matched"], true, "{r}");
    assert!(r["frames"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["peer"] == "Device"));

    let r = call(
        &client,
        "send_and_wait",
        json!({"session": id, "data": "HELLO", "peer": "App", "expect": "ACK", "timeout_ms": 5000}),
    )
    .await;
    assert_eq!(r["matched"], true, "{r}");
    assert!(r["frames"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["peer"] == "App"));

    // The log shows both injections (tx, peer = target) and both replies.
    let log = call(&client, "read", json!({"session": id, "after_seq": 0})).await;
    let frames = log["frames"].as_array().unwrap();
    let tx: Vec<_> = frames
        .iter()
        .filter(|f| f["dir"] == "tx")
        .map(|f| (f["peer"].clone(), f["text"].clone()))
        .collect();
    assert_eq!(
        tx,
        vec![
            (json!("Device"), json!("PING")),
            (json!("App"), json!("HELLO"))
        ]
    );

    // Unknown side.
    let r = call_raw(
        &client,
        "send",
        json!({"session": id, "data": "x", "peer": "nobody"}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("invalidInput"), "{}", text(&r));

    // A tap on two other PTYs is read-only.
    let (ma, sa, pa) = pty();
    let (mb, sb, pb) = pty();
    let t = call(
        &client,
        "open_serial_tap",
        json!({"a_port": pa, "b_port": pb, "a_name": "Host", "b_name": "Meter"}),
    )
    .await;
    assert_eq!(t["type"], "serialTap");
    assert_eq!(t["peers"], json!(["Host", "Meter"]));
    let r = call_raw(&client, "send", json!({"session": t["id"], "data": "x"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("invalidConfig"), "{}", text(&r));

    let ports = call(&client, "list_sessions", json!({})).await;
    assert_eq!(ports["sessions"].as_array().unwrap().len(), 2);

    call(&client, "close_session", json!({"session": t["id"]})).await;
    call(&client, "close_session", json!({"session": id})).await;
    assert!(std::fs::symlink_metadata(&vp).is_err());
    tokio::time::sleep(Duration::from_millis(10)).await;
    // SAFETY: fds owned by this test.
    unsafe {
        for fd in [prog, master, ma, sa, mb, sb] {
            libc::close(fd);
        }
    }
    client.cancel().await.unwrap();
}
