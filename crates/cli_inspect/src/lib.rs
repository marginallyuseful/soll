//! Inspect pipeline for the `soll inspect` sub-command.
//!
//! Computes the full transitive closure of both dependencies and dependents
//! for a given file, surfaces all node annotations, and supports both JSON
//! and SVG output with display and structural filtering.

pub mod annotate;
pub mod filter;
pub mod output;
pub mod traverse;
