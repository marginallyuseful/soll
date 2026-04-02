//! Built-in reducer implementations.
//!
//! These reducers form the default pipeline that reproduces the behavior
//! of the original [`GraphBuilder`](crate::build::GraphBuilder).

/// Barrel file classification based on re-export analysis.
pub mod barrel_classifier;
/// Content hash enrichment from pre-computed facts.
pub mod content_hash;
/// TypeScript extension probing for specifier resolution.
pub mod extension_probe;
/// Test file classification by path patterns.
pub mod test_classifier;
/// Workspace package specifier resolution.
pub mod workspace;
