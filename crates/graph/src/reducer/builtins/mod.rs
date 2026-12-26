//! Built-in reducer implementations.
//!
//! These reducers form the default pipeline that reproduces the behavior
//! of the original [`GraphBuilder`](crate::build::GraphBuilder).

/// Barrel file classification based on re-export analysis.
pub mod barrel_classifier;
/// Browser-test plugin graph reduction — materializes test→chunk edges from
/// the browser-test plugin snapshot into the import graph.
pub mod browser_test;
pub mod build_output;
/// Bun test configuration graph reduction — wires bunfig.toml, preload scripts,
/// env files, and test files into the import graph.
pub mod bun_config;
/// Bundler plugin graph reduction — materializes chunk nodes and chunk→source
/// edges from the bundler plugin snapshot into the import graph.
pub mod bundler;
pub mod compiled_output;
/// CSS pipeline graph reduction — wires chunk→postcss/tailwind config edges into
/// the import graph so config changes propagate to all affected chunks.
pub mod css_pipeline;
/// The file limit of a directory edge, shared by the Python and read-inputs reducers.
pub mod directory_limit;
/// Exact-match specifier resolution for root-relative, fully-specified imports.
pub mod exact_match;
/// TypeScript extension probing for specifier resolution.
pub mod extension_probe;
/// Tail reducer that classifies any remaining bare specifier as external.
pub mod external_fallback;
/// File-relative specifier resolution via path joining and file-set lookup.
pub mod file_relative;
/// GitHub Actions action file resolution for root-relative `.github/` specifiers.
pub mod gha;
pub mod import_patterns;
/// Runs one plugin reducer for the imports of script files or for the imports of other files.
pub mod importer_split;
/// Jest configuration graph reduction — wires config files, presets, and test
/// files into the import graph.
pub mod jest_config;
/// Kotlin package-qualified import resolution.
pub mod kotlin;
/// Package.json `imports` field resolution for `#`-prefixed specifiers.
pub mod package_imports;
/// Lockfile-based package specifier resolution.
pub mod package_manager;
/// Package node that links an unresolved workspace import to the manifest of its package.
pub mod package_node;
/// PHP namespace-qualified import resolution.
pub mod php;
/// Playwright configuration graph reduction — wires playwright.config and
/// global-setup files into browser-test nodes so config/setup changes
/// propagate to all affected browser tests.
pub mod playwright_config;
/// Python import resolution: one edge for each file that an import runs.
pub mod python;
/// Read input wiring: adds edges from a test or a source module to the files that it reads.
pub mod read_inputs;
/// Shared file-relative resolution utilities used by multiple reducers.
pub mod resolve_utils;
/// Rust module-path import resolution.
pub mod root_dirs;
pub mod rust;
/// Import edges for the files that a Rust file pulls in with an include macro.
pub mod rust_include_edges;
pub mod rust_path_edges;
/// Nextest filter expression enrichment for Rust test files.
pub mod rust_test_filter;
/// Edges from a Sass or Less file to the files that its load rules name.
pub mod stylesheet_loads;
pub mod symlink_folders;
pub mod symlink_targets;
/// TypeScript module resolution, replayed with oxc_resolver.
pub mod ts_replay;
/// Tsconfig dependency graph wiring — adds source→tsconfig and
/// tsconfig→extends_target edges so tsconfig changes propagate through
/// the affected-set BFS.
pub mod tsconfig_dep;
/// Vite configuration graph reduction — wires chunk→vite.config edges into
/// the import graph so config changes propagate to all affected chunks.
pub mod vite_config;
/// Vitest alias specifier resolution — rewrites import specifiers using
/// alias entries from vitest config facts, before workspace/external classification.
pub mod vitest_alias;
/// Vitest configuration graph reduction — wires config files, setup files, and
/// test files into the import graph.
pub mod vitest_config;
/// Workspace package specifier resolution.
pub mod workspace;
