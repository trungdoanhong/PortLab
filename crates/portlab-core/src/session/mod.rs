//! Session lifecycle, framing, logging, sending, repeat jobs. OWNER: agent "session".

mod jobs;
pub mod manager;
mod runtime;

pub use manager::SessionManager;
