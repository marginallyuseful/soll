//! Module resolution for soll.
//!
//! Provides the [`Resolve`](types::Resolve) trait and supporting types that
//! map raw import specifiers to concrete file paths or external package
//! markers. Language-specific resolvers (TypeScript, Rust) implement
//! this trait.

pub mod alias;
pub mod barrel;
pub mod cargo_targets;
pub mod compiled_output;
pub mod composite_discovery;
pub mod dependency_index;
pub mod extension_probing;
pub mod import_trace;
pub mod kotlin;
pub mod kotlin_index;
pub mod lockfile;
pub mod package_json;
pub mod package_json_discovery;
pub mod php;
pub mod php_index;
pub mod pnpm_discovery;
pub mod python;
pub mod python_index;
mod python_startup;
pub mod rust;
pub mod ts_replay;
pub mod tsconfig;
pub mod types;
pub mod typescript;
pub mod workspace_util;

pub use types::*;
