//! `filescope-cli` library component.
//!
//! Exposes the JSON output envelope types so that integration tests and
//! downstream consumers can import them without depending on the binary target.
//! The actual `filescope` binary entry-point lives in `main.rs`.

pub mod output;
