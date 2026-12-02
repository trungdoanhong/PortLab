//! Auto-responses, bridges, JS test scripts, protocol decoders, plugins.
//! OWNER: agent "features". Uses only `SessionManager`'s public API and the Bus.

pub mod auto_respond;
pub mod bridge;
pub mod decoders;
pub mod plugins;
pub mod script;

pub use auto_respond::AutoResponder;
pub use bridge::Bridges;
pub use decoders::DecoderRegistry;
pub use script::ScriptRunner;
