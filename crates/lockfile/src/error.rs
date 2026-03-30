//! Error types for lockfile parsing and processing.
//!
//! [`LockfileError`] is the single error type returned by all public functions
//! in this crate. It uses [`thiserror`] for ergonomic `Display` and `Error` impls.

/// Errors that can occur while reading, detecting, or parsing a lockfile.
///
/// All variants carry a human-readable description so that CLI and napi callers
/// can surface actionable messages without inspecting enum internals.
#[derive(Debug, thiserror::Error)]
pub enum LockfileError {
    /// The file extension or name does not match any known lockfile format.
    #[error("unsupported lockfile format: {0}")]
    UnsupportedFormat(String),

    /// A format-specific parse error (JSON, YAML, or custom text format).
    #[error("parse error: {0}")]
    Parse(String),

    /// An I/O error encountered while reading the lockfile.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
