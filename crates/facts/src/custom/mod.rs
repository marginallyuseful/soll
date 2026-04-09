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

/// `JestMockCollector` — detects `jest.mock('./path')` call patterns.
pub mod jest_mock;

/// `DynamicRequireCollector` — detects `require('./path')` call patterns.
pub mod dynamic_require;

/// `ReactLazyCollector` — detects `import()` expression patterns.
pub mod react_lazy;

/// `KotlinSpringRouteCollector` — extracts Spring route annotations from Kotlin files.
pub mod kotlin_spring_route;

/// `PhpExportCollector` — extracts top-level PHP class, interface, trait, enum,
/// function, and constant declarations from PHP source files.
pub mod php_exports;
