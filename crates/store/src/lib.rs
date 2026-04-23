//! # soll-store
//!
//! Cached fact types for the Soll persistent cache layer.
//!
//! This crate defines the serialization-stable types that represent parsed file
//! facts (imports, exports, test cases) as they are stored in and retrieved from
//! the on-disk cache. It depends on `soll-core` for the `Interner` type
//! so the v2 cache format can persist and restore the string table, eliminating
//! re-interning on warm starts.

pub mod blob_store;
pub mod chunk_overlay;
pub mod gc;
pub mod git_cache;
pub mod manifest;
pub mod pack;
pub mod plugin_store;
pub mod test_chunk_edges;
pub mod traits;
pub mod types;

pub use types::*;
