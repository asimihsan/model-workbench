//! Deterministic choices and bounded reduction for conformance tests.
//!
//! Supply an ordered menu of enabled commands and a trial that resets the
//! implementation, checks model legality, and reproduces the intended failure.
//! Schedule handling does not require linking the model checker or a test framework.

pub mod choices;
pub mod deletions;
pub mod subsequences;

pub use deletions::Trial;
