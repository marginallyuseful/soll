//! Import graph construction, affected-set computation, and content hashing.
//!
//! This crate builds and queries the directed acyclic graph (DAG) of file
//! dependencies. It consumes resolved imports from `filescope-parser` and
//! `filescope-resolver`, constructs forward (imports) and reverse (imported_by)
//! indices, and provides cycle detection and affected-set computation.

pub mod affected;
pub mod base_build;
pub mod build;
pub mod cycles;
pub mod facts_pipeline;
pub mod hash;
pub mod reducer;
pub mod types;

pub use affected::{AffectedSet, AffectedTestCase};
pub use base_build::BaseGraphBuilder;
pub use build::{GraphBuildResult, GraphBuilder};
pub use facts_pipeline::FactsPipelineBuilder;
pub use types::{ContentHash, EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};
