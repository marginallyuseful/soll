//! `filescope-discovery` — automatic source file discovery for FileScope.
//!
//! # Why this crate exists
//!
//! Before FileScope can parse imports or build a dependency graph, it needs to
//! know which source files exist in the project and which ones changed. This
//! crate provides that "file discovery" layer, abstracting over git operations
//! to produce a [`SourceSnapshot`] containing both the full file list and the
//! optional change set.
//!
//! # How to use
//!
//! ```rust
//! use filescope_discovery::{DiscoveryOptions, SourceSnapshot};
//!
//! // Configure discovery with defaults (Auto mode, no change detection).
//! let opts = DiscoveryOptions::default();
//!
//! // In the future, pass `opts` to a discoverer implementation:
//! // let snapshot = GitDiscoverer::new(root).discover(&opts)?;
//! ```

pub mod error;
pub mod types;

pub use error::DiscoveryError;
pub use types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};
