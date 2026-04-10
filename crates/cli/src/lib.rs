//! `filescope-cli` library component.
//!
//! Exposes the JSON output envelope types and shared graph construction
//! so that integration tests and downstream consumers can import them
//! without depending on the binary target. The actual `filescope` binary
//! entry-point lives in `main.rs`.

pub mod affected;
pub mod diagnose;
pub mod explain;
pub mod file_set_hash;
pub mod graph_builder;
pub mod inspect;
pub mod output;
