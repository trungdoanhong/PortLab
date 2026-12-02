//! PortLab core engine. No Tauri dependency: everything here is testable with
//! `cargo test -p portlab-core`. The Tauri shell (`src-tauri`) only talks to [`Engine`].

pub mod bus;
pub mod config;
pub mod device;
pub mod engine;
pub mod error;
pub mod features;
pub mod pipeline;
pub mod session;
pub mod store;
pub mod transport;
pub mod types;

pub use bus::Bus;
pub use engine::{Engine, EngineOptions};
pub use error::{Error, Result};
pub use types::*;
