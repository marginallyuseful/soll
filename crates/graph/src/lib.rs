//! Import graph construction, affected-set computation, and content hashing.
//!
//! This crate builds and queries the directed acyclic graph (DAG) of file
//! dependencies. It extracts per-file facts, constructs forward (imports) and
//! reverse (imported_by) indices via a composable reducer pipeline, and provides
//! cycle detection and affected-set computation.

pub mod affected;
pub mod base_build;
pub mod cached_builder;
#[cfg(test)]
mod cached_builder_race_tests;
pub mod compose;
pub mod cycles;
pub mod directory_dependents;
pub mod dirty_overlay;
mod dirty_paths_vfs;
pub mod facts_pipeline;
pub mod file_set_hash;
pub mod graph_cache;
mod importer_seeds;
pub mod reducer;
pub mod resolution_stamp;
pub mod types;

pub use affected::{AffectedSet, SelectionTask};
pub use base_build::BaseGraphBuilder;
pub use facts_pipeline::{FactsPipelineBuilder, GraphBuildResult};
pub use importer_seeds::{importer_seed_files, seed_ids_with_importers};
pub use types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};

/// Re-export ContentHash from the facts crate (canonical source).
pub use soll_facts::types::ContentHash;
