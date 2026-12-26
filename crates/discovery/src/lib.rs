//! `soll-discovery` — automatic source file discovery for Soll.
//!
//! # Why this crate exists
//!
//! Before Soll can parse imports or build a dependency graph, it needs to
//! know which source files exist in the project and which ones changed. This
//! crate provides that "file discovery" layer, abstracting over git operations
//! to produce a [`SourceSnapshot`] containing both the full file list and the
//! optional change set.
//!
//! # How to use
//!
//! ```rust
//! use soll_discovery::{DiscoveryOptions, ExplicitSources, SourceDiscovery};
//! use std::path::{Path, PathBuf};
//!
//! let mut sources = ExplicitSources::new(vec![
//!     PathBuf::from("/project/src/main.ts"),
//!     PathBuf::from("/project/src/utils.ts"),
//! ]);
//!
//! let options = DiscoveryOptions::default();
//! let snapshot = sources.discover(Path::new("/project"), &options).unwrap();
//! assert_eq!(snapshot.all_files.len(), 2);
//! ```

pub mod cargo;
pub mod cargo_dependents;
pub mod cargo_legacy;
pub mod cargo_selection;
pub mod cargo_version_readers;
pub mod ci;
pub mod composer;
pub mod error;
pub mod explicit;
pub(crate) mod filter;
pub mod git;
pub mod gradle;
pub mod ignored;
pub mod maven;
pub mod pack_vfs;
pub mod revision_tree;
pub mod traits;
pub mod types;

pub use cargo::CargoWorkspaceDiscovery;
pub use composer::ComposerWorkspaceDiscovery;
pub use error::DiscoveryError;
pub use explicit::ExplicitSources;
pub use git::{working_tree_warnings, GitSourceDiscovery, WorkingTreeWarning};
pub use gradle::GradleWorkspaceDiscovery;
pub use ignored::IgnoreRules;
pub use maven::MavenWorkspaceDiscovery;
pub use pack_vfs::GitPackVfs;
pub use revision_tree::RevisionTree;
pub use traits::SourceDiscovery;
pub use types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};
