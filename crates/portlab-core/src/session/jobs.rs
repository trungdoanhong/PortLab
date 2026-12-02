//! Background send jobs: periodic repeat and file streaming.
//!
//! Each job runs on its own tokio task, holds only a `Weak` reference to the
//! manager, stops when cancelled (`stop_repeat`, session close) and always ends
//! with exactly one `Event::RepeatDone`.

use super::manager::SessionManager;
use crate::types::{ErrorCode, Event, JobId, SessionId, Target};
use std::sync::Weak;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

pub(super) struct RepeatJob {
    pub job: JobId,
    pub session: SessionId,
    pub data: Vec<u8>,
    pub target: Target,
    pub interval: Duration,
    pub count: Option<u32>,
}

pub(super) struct FileJob {
    pub job: JobId,
    pub session: SessionId,
    pub file: tokio::fs::File,
    pub path: String,
    pub chunk_size: usize,
    pub delay: Duration,
    pub target: Target,
}

fn emit_error(mgr: &Weak<SessionManager>, session: SessionId, code: ErrorCode, message: String) {
    if let Some(m) = mgr.upgrade() {
        m.bus().emit(Event::Error {
            session: Some(session),
            code,
            message,
        });
    }
}

fn finish(mgr: &Weak<SessionManager>, job: JobId) {
    if let Some(m) = mgr.upgrade() {
        m.finish_job(job);
    }
}

/// Errors after which retrying the same send is pointless.
fn is_fatal(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::NotFound | ErrorCode::InvalidInput | ErrorCode::InvalidConfig
    )
}

pub(super) async fn run_repeat(
    mgr: Weak<SessionManager>,
    job: RepeatJob,
    mut cancel: watch::Receiver<bool>,
) {
    let mut ticker = tokio::time::interval(job.interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut sent: u32 = 0;
    // An error is reported once per streak of failures, not once per tick.
    let mut failing = false;

    loop {
        if job.count.is_some_and(|c| sent >= c) {
            break;
        }
        tokio::select! {
            _ = cancel.changed() => break,
            _ = ticker.tick() => {}
        }
        let Some(m) = mgr.upgrade() else { break };
        let result = tokio::select! {
            _ = cancel.changed() => break,
            r = m.send_bytes(job.session, job.data.clone(), job.target.clone()) => r,
        };
        drop(m);
        match result {
            Ok(_) => {
                sent = sent.saturating_add(1);
                failing = false;
            }
            Err(e) if is_fatal(e.code) => {
                emit_error(
                    &mgr,
                    job.session,
                    e.code,
                    format!("repeat stopped: {}", e.message),
                );
                break;
            }
            Err(e) => {
                if !failing {
                    failing = true;
                    emit_error(
                        &mgr,
                        job.session,
                        e.code,
                        format!("repeat send failed (will keep trying): {}", e.message),
                    );
                }
            }
        }
    }
    tracing::debug!(
        job = job.job,
        session = job.session,
        sent,
        "repeat job finished"
    );
    finish(&mgr, job.job);
}

pub(super) async fn run_send_file(
    mgr: Weak<SessionManager>,
    mut job: FileJob,
    mut cancel: watch::Receiver<bool>,
) {
    let mut buf = vec![0u8; job.chunk_size];
    let mut total: u64 = 0;
    'outer: loop {
        // Fill a whole chunk unless EOF comes first.
        let mut filled = 0;
        while filled < buf.len() {
            match job.file.read(&mut buf[filled..]).await {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let err = crate::error::Error::from(e);
                    emit_error(
                        &mgr,
                        job.session,
                        err.code,
                        format!("send file {}: read failed: {}", job.path, err.message),
                    );
                    break 'outer;
                }
            }
        }
        if filled == 0 {
            break;
        }
        let Some(m) = mgr.upgrade() else { break };
        let result = tokio::select! {
            _ = cancel.changed() => break,
            r = m.send_bytes(job.session, buf[..filled].to_vec(), job.target.clone()) => r,
        };
        drop(m);
        if let Err(e) = result {
            emit_error(
                &mgr,
                job.session,
                e.code,
                format!(
                    "send file {} stopped after {total} bytes: {}",
                    job.path, e.message
                ),
            );
            break;
        }
        total += filled as u64;
        if filled < buf.len() {
            break; // EOF
        }
        if !job.delay.is_zero() {
            tokio::select! {
                _ = cancel.changed() => break,
                _ = tokio::time::sleep(job.delay) => {}
            }
        } else if *cancel.borrow() {
            break;
        }
    }
    tracing::info!(job = job.job, session = job.session, bytes = total, path = %job.path, "send file finished");
    finish(&mgr, job.job);
}
