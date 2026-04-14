//! Jest configuration file parsing for Soll.
//!
//! This crate extracts static file references and pattern lists from Jest
//! configuration files (`jest.config.json`, `jest.config.js`, etc.) so that
//! the Soll graph can include Jest-specific file relationships — presets,
//! transformers, environment packages, setup files — in its affected-set
//! computation.
//!
//! # Entry points
//!
//! - [`parse_json`] — parse a pre-decoded `serde_json::Value` (JSON configs).
//! - [`parse_js`] — parse an oxc `Program` AST (JS/TS configs).
//!
//! # Output
//!
//! Every parser returns a [`JestConfig`] with:
//! - [`JestConfig::file_refs`] — static file/package specifiers found in known keys.
//! - [`JestConfig::test_match`] — glob patterns for test files (with Jest defaults).
//! - [`JestConfig::test_path_ignore_patterns`] — ignore globs.
//! - [`JestConfig::skipped`] — keys that could not be statically extracted.

pub mod js;
pub mod json;
pub mod types;

pub use js::parse_js;
pub use json::parse_json;
pub use types::{ConfigFileRef, ConfigOption, JestConfig, SkipReason, SkippedConfigKey};
