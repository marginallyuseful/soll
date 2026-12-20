//! Fast, zero-dependency parser for the Git index (`.git/index`) binary format.
//!
//! # Why this crate exists
//!
//! Git's index file contains per-entry mtime and size fields — the same data
//! `git status` uses for cheap change detection.  Reading these fields directly
//! is orders of magnitude faster than calling `stat(2)` on every tracked file
//! or shelling out to `git`.  This crate exposes the parsed data so the
//! soll cache layer can invalidate stale entries in microseconds.
//!
//! # Quick start
//!
//! ```rust,no_run
//! use soll_git_index::GitIndex;
//!
//! let data = std::fs::read(".git/index").unwrap();
//! if let Some(index) = GitIndex::parse(&data) {
//!     println!("{} tracked files", index.len());
//! }
//! ```

pub mod blob_oid;
pub mod parse;
pub mod racy_record;
pub mod validator;

pub use parse::{GitIndex, IndexEntry, IndexIdentity, IndexStat};
pub use validator::{
    scan_working_tree, scan_working_tree_recorded, CacheValidator, WorkingTreeScan,
};
