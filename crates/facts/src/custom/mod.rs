//! User-defined and language-specific extension points.
//!
//! This module provides the `FactCollector` trait and built-in implementations
//! that allow downstream crates (and eventually user-supplied plugins) to attach
//! extra fact kinds beyond the built-in import/export extraction.
//!
//! The four built-in collectors replace the tree-sitter-based `QueryRunner`
//! system (removed in FC-006). Each collector walks the oxc AST after the core
//! parse and contributes additional facts to the pipeline via [`CollectorOutput`].
//!
//! [`CollectorOutput`]: traits::CollectorOutput

/// Core trait, context, and output types for fact collectors.
pub mod traits;

/// Registry that owns and composes [`traits::FactCollector`] instances.
pub mod registry;

/// `JestMockCollector` — detects `jest.requireActual('./path')` call patterns.
pub mod jest_mock;

/// `VitestMockCollector` — detects `vi.mock('./path')` and related Vitest call patterns.
pub mod vitest_mock;

/// `ReadInputsCollector` records the files that a test or a source module reads without an import.
pub mod read_inputs;

/// `VitestInSourceCollector` — detects `import.meta.vitest` usage and `@vitest-environment`
/// directives in TypeScript and JavaScript files.
pub mod vitest_in_source;

/// `JestConfigCollector` — extracts Jest configuration from `jest.config.*` files.
pub mod jest_config;

/// `VitestConfigCollector` — extracts Vitest configuration from `vitest.config.*` and
/// `vitest.workspace.*` files.
pub mod vitest_config;

/// `DynamicRequireCollector` — detects `require('./path')` call patterns.
pub mod dynamic_require;

/// `ReactLazyCollector` — detects `import()` expression patterns.
pub mod react_lazy;

pub mod non_literal;

pub mod import_pattern;

/// `KotlinSpringRouteCollector` — extracts Spring route annotations from Kotlin files.
pub mod kotlin_spring_route;

/// `PhpExportCollector` — extracts top-level PHP class, interface, trait, enum,
/// function, and constant declarations from PHP source files.
pub mod php_exports;

/// `RustCfgCollector` — propagates `#[cfg(test)]` from block `mod` bodies to imports.
pub mod rust_cfg;

/// `RustTestDetector` — detects `#[cfg(test)] mod` blocks and `#[test]` functions.
pub mod rust_test;

/// `RustMacroUseCollector` — detects `#[macro_use]` on mod and extern crate declarations.
pub mod rust_macro_use;

/// `RustIncludeCollector` records the files that a Rust file pulls in with `include!`, `include_str!` and `include_bytes!`.
pub mod rust_includes;
pub mod rust_items;
pub mod rust_path_refs;

/// `RustVisibilityCollector` — extracts visibility modifiers from items inside inline mod bodies.
pub mod rust_visibility;

/// `BunConfigCollector` — extracts Bun test configuration from `bunfig.toml` files.
pub mod bun_config;

/// `ViteConfigCollector` — marks `vite.config.*` source files with a `'vite_config'` annotation.
pub mod vite_config;

/// `CssPipelineCollector` — marks `postcss.config.*` and `tailwind.config.*` source files
/// with a `'css_pipeline_config'` annotation.
pub mod css_pipeline;

/// `PlaywrightConfigCollector` — marks `playwright.config.*` files with a `'playwright_config'`
/// annotation and global-setup/teardown files with a `'playwright_setup'` annotation.
pub mod playwright_config;

/// `TsconfigDepCollector` — marks `tsconfig.json` / `tsconfig.*.json` data files and records
/// their `extends` target for out-of-band config dependency tracking.
pub mod tsconfig_dep;

/// Reads the Sass and Less load paths of a Vite or Vitest config.
pub mod stylesheet_load_paths;
