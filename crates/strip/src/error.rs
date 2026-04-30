//! Error types for `soll-strip`.
//!
//! Subsequent tasks expand this enum with real failure modes (parse failure,
//! invalid encoding, git lookup failure). The scaffold ships with a single
//! `NotImplemented` variant so callers can compile against the public API
//! before stages 2-5 land.

use std::fmt;

/// Top-level error type for the strip pipeline.
#[derive(Debug)]
pub enum StripError {
    /// Returned by the scaffold pipeline for any non-trivial input. Removed
    /// once the full algorithm lands.
    NotImplemented,
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::NotImplemented => write!(f, "strip pipeline is not yet implemented"),
        }
    }
}

impl std::error::Error for StripError {}
