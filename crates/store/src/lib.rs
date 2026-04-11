//! # filescope-store
//!
//! Cached fact types for the FileScope persistent cache layer.
//!
//! This crate defines the serialization-stable types that represent parsed file
//! facts (imports, exports, test cases) as they are stored in and retrieved from
//! the on-disk cache. It depends on `filescope-core` for the `Interner` type
//! so the v2 cache format can persist and restore the string table, eliminating
//! re-interning on warm starts.

pub mod flat_file;
pub mod memory;
pub mod traits;
pub mod types;

pub use types::*;
