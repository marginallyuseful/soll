//! Reducer framework for composable graph transforms.
//!
//! The reducer pipeline transforms a base [`ImportGraph`](crate::types::ImportGraph)
//! (nodes only, no edges) into a fully resolved, enriched graph by running a
//! sequence of typed reducers:
//!
//! 1. **SpecifierReducers** — resolve import specifiers to file IDs or external packages.
//! 2. **GraphReducers** — transform the graph structure (e.g. cycle breaking, barrel collapsing).
//! 3. **EnrichmentReducers** — attach metadata to nodes/edges (e.g. test classification, hashes).

pub mod builtins;
pub mod cache;
pub mod pipeline;
pub mod traits;
pub mod types;

pub use types::CacheScope;
