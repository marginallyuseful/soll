//! Built-in tree-sitter query templates for common dynamic-import patterns.
//!
//! # Why this module exists
//!
//! The static import/export extractor handles ES module `import` and `export`
//! statements, but several widely-used patterns inject module dependencies at
//! runtime in ways that are invisible to pure AST-level import analysis:
//!
//! - `jest.mock('./path')` — test-time module replacement
//! - `require('./path')` — CommonJS dynamic loading
//! - `React.lazy(() => import('./path'))` — code-split lazy loading
//!
//! This module ships these patterns as pre-validated S-expression templates so
//! that extractors and graph builders can detect them without every caller
//! having to author and test raw `.scm` query strings.
//!
//! # How to use
//!
//! Pick a [`BuiltinTemplate`] variant and pass its [`query_source`] and
//! [`language`] to [`super::query_runner::QueryRunner::new`]:
//!
//! ```no_run
//! use filescope_facts::custom::query_runner::QueryRunner;
//! use filescope_facts::custom::templates::BuiltinTemplate;
//!
//! let runner = QueryRunner::new(
//!     BuiltinTemplate::JestMock.query_source(),
//!     BuiltinTemplate::JestMock.language(),
//! ).unwrap();
//!
//! let captures = runner.run(b"jest.mock('./utils');");
//! ```

use filescope_core::Language;

// ---------------------------------------------------------------------------
// Query source constants
// ---------------------------------------------------------------------------

/// S-expression query that captures the module specifier in `jest.mock('…')` calls.
///
/// Matches any `call_expression` where the callee is `jest.mock` and the first
/// argument is a string literal.  The `#eq?` predicates prevent false positives
/// from other member calls such as `foo.mock(…)`.
const JEST_MOCK_QUERY: &str = r#"(call_expression
  function: (member_expression
    object: (identifier) @_obj
    property: (property_identifier) @_method)
  arguments: (arguments
    (string) @specifier)
  (#eq? @_obj "jest")
  (#eq? @_method "mock"))"#;

/// S-expression query that captures the module specifier in `require('…')` calls.
///
/// Matches any `call_expression` whose callee is an identifier named `require`
/// and whose sole argument is a string literal.  The `#eq?` predicate avoids
/// matching other single-argument string calls such as `resolve('./path')`.
const DYNAMIC_REQUIRE_QUERY: &str = r#"(call_expression
  function: (identifier) @_fn
  arguments: (arguments
    (string) @specifier)
  (#eq? @_fn "require"))"#;

/// S-expression query that captures the module specifier from `import('…')` expressions.
///
/// Targets the dynamic `import()` call expression (the inner expression inside a
/// `React.lazy(() => import('./path'))` or bare `lazy(() => import('./path'))` call).
/// Matching the `import()` node directly rather than the outer lazy wrapper keeps
/// the query simple and works regardless of whether the callee is `React.lazy` or
/// a destructured `lazy`.
const REACT_LAZY_QUERY: &str = r#"(call_expression
  function: (import)
  arguments: (arguments
    (string) @specifier))"#;

// ---------------------------------------------------------------------------
// BuiltinTemplate enum
// ---------------------------------------------------------------------------

/// A named built-in tree-sitter query template for a common dynamic-import pattern.
///
/// Each variant encapsulates a pre-validated `.scm` S-expression query and the
/// [`Language`] it targets.  Use [`query_source`] and [`language`] to feed the
/// template into a [`super::query_runner::QueryRunner`].
///
/// Call [`all`] to iterate every available template — useful when registering
/// all built-ins with an extraction pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinTemplate {
    /// Detects `jest.mock('./path')` calls so test-time module replacements
    /// appear as dependency edges in the graph.
    JestMock,
    /// Detects `require('./path')` calls so CommonJS dynamic dependencies are
    /// visible to the static analyzer.
    DynamicRequire,
    /// Detects the `import('./path')` expression inside `React.lazy(…)` and
    /// `lazy(…)` wrappers so code-split boundaries become graph edges.
    ReactLazy,
}

impl BuiltinTemplate {
    /// Return the kebab-case name for this template.
    ///
    /// Used as the key in `<builtin:NAME>` sentinel paths and for display
    /// in error messages.
    pub fn name(&self) -> &'static str {
        match self {
            BuiltinTemplate::JestMock => "jest-mock",
            BuiltinTemplate::DynamicRequire => "dynamic-require",
            BuiltinTemplate::ReactLazy => "react-lazy",
        }
    }

    /// Return the `.scm` S-expression query source for this template.
    ///
    /// The returned string is suitable for passing directly to
    /// [`super::query_runner::QueryRunner::new`].  It is guaranteed to compile
    /// without error against the language returned by [`language`].
    pub fn query_source(&self) -> &'static str {
        match self {
            BuiltinTemplate::JestMock => JEST_MOCK_QUERY,
            BuiltinTemplate::DynamicRequire => DYNAMIC_REQUIRE_QUERY,
            BuiltinTemplate::ReactLazy => REACT_LAZY_QUERY,
        }
    }

    /// Return the [`Language`] this template's query is written for.
    ///
    /// All current built-in templates target [`Language::TypeScript`] because
    /// `jest.mock`, `require`, and `React.lazy` are JavaScript/TypeScript
    /// patterns.  The TypeScript grammar also parses plain JavaScript, making
    /// this a safe default for both `.ts` and `.js` source files.
    pub fn language(&self) -> Language {
        match self {
            BuiltinTemplate::JestMock
            | BuiltinTemplate::DynamicRequire
            | BuiltinTemplate::ReactLazy => Language::TypeScript,
        }
    }

    /// Return a slice containing every built-in template.
    ///
    /// The slice is statically allocated and always contains the same three
    /// entries in declaration order: [`JestMock`], [`DynamicRequire`],
    /// [`ReactLazy`].  Use this to register all templates with a pipeline or
    /// to iterate them for batch validation.
    ///
    /// [`JestMock`]: BuiltinTemplate::JestMock
    /// [`DynamicRequire`]: BuiltinTemplate::DynamicRequire
    /// [`ReactLazy`]: BuiltinTemplate::ReactLazy
    pub fn all() -> &'static [BuiltinTemplate] {
        &[
            BuiltinTemplate::JestMock,
            BuiltinTemplate::DynamicRequire,
            BuiltinTemplate::ReactLazy,
        ]
    }
}
