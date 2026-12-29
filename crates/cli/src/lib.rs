//! `soll-cli` library component.
//!
//! Exposes the JSON output envelope types and shared graph construction
//! so that integration tests and downstream consumers can import them
//! without depending on the binary target. The actual `soll` binary
//! entry-point lives in `main.rs`.

pub mod affected;
pub mod base_blob;
pub mod bazel_labels;
pub mod diagnose;
pub mod explain;
pub mod generated_setup;
pub mod graph_builder;
pub mod manifest_changes;
pub mod output;
pub mod phase_clock;
pub mod python_taint;
pub mod trace_audit;
pub mod unlinked_outputs;
