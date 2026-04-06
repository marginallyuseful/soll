//! Built-in reducer implementations.
//!
//! These reducers form the default pipeline that reproduces the behavior
//! of the original [`GraphBuilder`](crate::build::GraphBuilder).

/// Barrel file classification based on re-export analysis.
pub mod barrel_classifier;
/// TypeScript extension probing for specifier resolution.
pub mod extension_probe;
/// Lockfile-based package specifier resolution.
pub mod package_manager;
/// Workspace package specifier resolution.
pub mod workspace;
