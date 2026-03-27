//! napi-rs bindings for the filescope graph engine.
//!
//! Exposes the Rust core (parsing, resolution, graph construction,
//! affected-set computation) to Node.js via napi-rs. This is the
//! bridge consumed by the `@file-scopr/jest` adapter and other
//! npm packages.

pub mod conversions;
pub mod graph_api;
