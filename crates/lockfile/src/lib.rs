//! Lockfile parsing, composite hashing, and dependency diff for Soll.
//!
//! This crate provides the lockfile-based dependency change detection pipeline:
//!
//! 1. **Parse** — reads lockfiles in npm, pnpm, yarn classic, yarn berry, and bun
//!    formats into a uniform [`ParsedLockfile`] structure.
//! 2. **Hash** — computes per-package BLAKE3 composite hashes that cover each
//!    package's own identity plus its entire resolved dependency subtree.
//! 3. **Diff** — compares two sets of composite hashes and returns the set of
//!    changed package names.
//!
//! The diff output feeds into [`soll_graph`]'s affected-set BFS so that
//! source files importing changed packages are correctly included in the result.

mod ambient_types;
pub mod composite;
pub mod diff;
pub mod error;
mod importers;
pub mod manifest;
mod package_json;
pub mod parser;
pub mod parsers;
pub mod types;

pub use error::LockfileError;
pub use types::{LockfileFormat, PackageCompositeHash, PackageSnapshot, ParsedLockfile};
