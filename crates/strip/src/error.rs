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
    /// tree-sitter produced one or more `ERROR` nodes for either input. The
    /// `side` field identifies which buffer failed and the `byte_offset` points
    /// at the first error node's start in that buffer.
    ParseFailed { side: ParseSide, byte_offset: usize },
    /// Unused legacy variant kept until the full pipeline lands. Removed in
    /// Task 9 ("Top-level strip wiring").
    NotImplemented,
}

/// Identifies which buffer a `ParseFailed` came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseSide {
    Before,
    After,
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::ParseFailed { side, byte_offset } => write!(
                f,
                "tree-sitter parse failure on {side:?} side at byte {byte_offset}"
            ),
            StripError::NotImplemented => write!(f, "strip pipeline is not yet implemented"),
        }
    }
}

impl std::error::Error for StripError {}
