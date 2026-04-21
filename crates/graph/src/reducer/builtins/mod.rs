//! Built-in reducer implementations.
//!
//! These reducers form the default pipeline that reproduces the behavior
//! of the original [`GraphBuilder`](crate::build::GraphBuilder).

/// Barrel file classification based on re-export analysis.
pub mod barrel_classifier;
/// Bun test configuration graph reduction — wires bunfig.toml, preload scripts,
/// env files, and test files into the import graph.
pub mod bun_config;
/// Exact-match specifier resolution for root-relative, fully-specified imports.
pub mod exact_match;
/// TypeScript extension probing for specifier resolution.
pub mod extension_probe;
/// File-relative specifier resolution via path joining and file-set lookup.
pub mod file_relative;
/// GitHub Actions action file resolution for root-relative `.github/` specifiers.
pub mod gha;
/// Jest configuration graph reduction — wires config files, presets, and test
/// files into the import graph.
pub mod jest_config;
/// Kotlin package-qualified import resolution.
pub mod kotlin;
/// Miniflare worker ref graph reduction — wires Miniflare test files to worker
/// source entry points via wrangler config annotations.
pub mod miniflare_worker_ref;
/// Lockfile-based package specifier resolution.
pub mod package_manager;
/// PHP namespace-qualified import resolution.
pub mod php;
/// Shared file-relative resolution utilities used by multiple reducers.
pub mod resolve_utils;
/// Rust module-path import resolution.
pub mod rust;
/// Nextest filter expression enrichment for Rust test files.
pub mod rust_test_filter;
/// Tsconfig paths alias resolution for bare specifiers.
pub mod tsconfig_paths;
/// Vitest alias specifier resolution — rewrites import specifiers using
/// alias entries from vitest config facts, before workspace/external classification.
pub mod vitest_alias;
/// Vitest configuration graph reduction — wires config files, setup files, and
/// test files into the import graph.
pub mod vitest_config;
/// Workspace package specifier resolution.
pub mod workspace;
/// Wrangler config specifier resolution — rewrites `cloudflare:*` specifiers
/// using the nearest wrangler config's `main` entry point.
pub mod wrangler_config;
