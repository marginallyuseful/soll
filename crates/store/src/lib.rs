//! # filescope-store
//!
//! Cached fact types for the FileScope persistent cache layer.
//!
//! This crate defines the serialization-stable types that represent parsed file
//! facts (imports, exports, test cases) as they are stored in and retrieved from
//! the on-disk cache. It intentionally has **no dependency on `filescope-core`**
//! so that the cache schema can evolve independently of the in-memory graph
//! representation.

pub mod memory;
pub mod redb_cache;
pub mod traits;
pub mod types;

pub use types::*;
