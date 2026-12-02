//! Pure data processing: framing, encoding, checksums, matching, stats.
//! OWNER: agent "pipeline". No I/O, no tokio. Heavily unit-tested.

pub mod checksum;
pub mod encoder;
pub mod framer;
pub mod matcher;
pub mod stats;

pub use checksum::compute as checksum;
pub use encoder::{encode_payload, escape_for_display, parse_hex, to_hex, unescape};
pub use framer::Framer;
pub use matcher::Matcher;
pub use stats::StatsTracker;
