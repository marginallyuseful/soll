//! Vitest configuration file parsing for Soll.
//!
//! This crate extracts static file references and pattern lists from Vitest
//! configuration files (`vitest.config.ts`, `vitest.config.js`, etc.) so that
//! the Soll graph can include Vitest-specific file relationships — setup files,
//! environment packages, reporters — in its affected-set computation.
//!
//! # Entry points
//!
//! - [`parse_js`] — parse an oxc `Program` AST (JS/TS configs).
//! - [`parse_workspace_js`] — parse an oxc `Program` AST (JS/TS workspace configs).
//! - [`parse_workspace_json`] — parse a pre-decoded `serde_json::Value` (JSON workspace configs).
//!
//! # Output
//!
//! The JS/TS parsers return a [`VitestConfig`] (or `Option<VitestConfig>`) with:
//! - [`VitestConfig::file_refs`] — static file/package specifiers found in known keys.
//! - [`VitestConfig::include`] — glob patterns for test files (with Vitest defaults).
//! - [`VitestConfig::exclude`] — ignore globs.
//! - [`VitestConfig::skipped`] — keys that could not be statically extracted.
//!
//! The workspace parser returns a [`VitestWorkspace`] with:
//! - [`VitestWorkspace::project_globs`] — glob patterns expanding to project directories.
//! - [`VitestWorkspace::inline_projects`] — inline project config objects.
//! - [`VitestWorkspace::skipped`] — entries that could not be statically extracted.

pub mod js;
pub mod json;
pub mod types;

pub use js::parse_imported_module;
pub use js::parse_js;
pub use js::parse_workspace_js;
pub use json::parse_workspace_json;
pub use types::*;
