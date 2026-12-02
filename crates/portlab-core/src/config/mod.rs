//! Settings, device profiles, workspaces (+ schema migration), built-in templates.
//! OWNER: agent "device-config".
//!
//! Layout of the data dir:
//!   settings.json
//!   profiles.json          (Vec<DeviceProfile>)
//!   plugins/<id>/plugin.json
//!   workspaces/            (default folder offered by Save dialogs)

mod fsutil;
pub mod store;
pub mod templates;
pub mod workspace;

pub use store::ConfigStore;
pub use templates::builtin_templates;
pub use workspace::{load_workspace, migrate, save_workspace};
