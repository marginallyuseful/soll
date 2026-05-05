//! napi-rs bindings for the soll graph engine.
//!
//! Exposes the Rust core (parsing, resolution, graph construction,
//! affected-set computation) to Node.js via napi-rs. This is the
//! bridge consumed by the `@soll/jest` adapter and other
//! npm packages.

pub mod conversions;
pub mod get_graph;
pub mod graph_api;
