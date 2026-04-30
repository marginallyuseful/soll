//! Error types for `soll-strip`.

use std::fmt;

/// Top-level error type for the strip pipeline.
#[derive(Debug)]
pub enum StripError {
    /// tree-sitter produced one or more `ERROR` nodes for either input. The
    /// `side` field identifies which buffer failed and the `byte_offset` points
    /// at the first error node's start in that buffer.
    ParseFailed { side: ParseSide, byte_offset: usize },
    /// One of the input buffers is not valid UTF-8. The `side` field
    /// identifies which buffer failed.
    InvalidEncoding { side: ParseSide },
}

/// Identifies which buffer an error came from.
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
            StripError::InvalidEncoding { side } => {
                write!(f, "{side:?} input is not valid UTF-8")
            }
        }
    }
}

impl std::error::Error for StripError {}
