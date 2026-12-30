//! Versioned evidence about which parts of a specification were exercised.
pub mod live;
pub mod manifest;
mod report;
pub mod v3;
mod writer;

/// Maximum number of explicitly named events in a witness probe.
pub const QUALITY_EVENT_LIMIT: usize = 64;
