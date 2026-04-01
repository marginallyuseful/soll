//! Error types for source discovery operations.
//!
//! [`DiscoveryError`] is the single error type returned by all public functions
//! in this crate. It uses [`thiserror`] for ergonomic `Display` and `Error` impls.

/// Errors that can occur during source discovery.
///
/// All variants carry a human-readable description so that CLI and napi callers
/// can surface actionable messages without inspecting enum internals.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// A git operation (via gix) failed.
    ///
    /// Wraps any upstream git library error into a boxed trait object so that
    /// this crate does not leak implementation details of the git backend.
    #[error("git error: {0}")]
    Git(#[from] Box<dyn std::error::Error + Send + Sync>),

    /// An I/O error encountered during discovery.
    ///
    /// Typically occurs when reading directory entries or checking file metadata.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// The specified base ref could not be resolved.
    ///
    /// Returned when the user provides a base ref (e.g. `"main"`, `"HEAD~1"`)
    /// that does not exist in the repository or cannot be parsed.
    #[error("invalid base ref '{ref_name}': {reason}")]
    InvalidBaseRef {
        /// The ref that failed to resolve.
        ref_name: String,
        /// Why it failed.
        reason: String,
    },
}
