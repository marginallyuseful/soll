//! Plugin system for composing fact collectors, reducers, and CLI projections.
//!
//! The [`Plugin`] trait groups related components into a single cohesive unit.
//! Plugins are compile-time Rust crates statically linked into the soll binary.
//! The [`PluginRegistry`] assembles fact collector registries and reducer
//! pipelines from all registered plugins.

pub mod builtins;
pub mod registry;
pub mod traits;
