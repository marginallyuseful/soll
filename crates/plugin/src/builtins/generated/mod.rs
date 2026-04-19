//! Generated-file freshness sub-modules.
//!
//! This module groups components that implement detection and maintenance of
//! `@soll-generated` headers in dist files. The sub-modules are assembled here
//! so they can be used by the `GeneratedFreshnessPlugin` without polluting the
//! top-level `builtins` namespace.

pub mod collector;
pub mod comment_syntax;
pub mod config;
pub mod header;
pub mod input_hash;
pub mod reducer;
