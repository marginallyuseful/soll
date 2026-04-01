//! User-defined and language-specific extension points.
//!
//! This module provides traits and helpers that allow downstream crates (and
//! eventually user-supplied plugins) to attach extra fact kinds beyond the
//! built-in import/export extraction.

/// Extractor configuration loading from `filescope.toml`.
pub mod config;

/// Tree-sitter query runner for executing `.scm` queries against source code.
pub mod query_runner;

/// Built-in query templates for common dynamic-import patterns.
pub mod templates;
