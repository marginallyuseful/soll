use filescope_core::{FileId, ModuleSpecifier, Span, SymbolId};

/// A single named binding pulled from an import statement.
///
/// For `import { foo as bar } from './mod'`, `imported` is `foo` and
/// `local` is `bar`. When there is no alias, both point to the same interned string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedName {
    pub local: SymbolId,
    pub imported: SymbolId,
}

/// A fully parsed static import statement.
///
/// Captures the module specifier, all named/default/namespace bindings,
/// whether the import is type-only, and whether it is a bare side-effect
/// import (e.g. `import './polyfill'`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRecord {
    pub specifier: ModuleSpecifier,
    pub names: Vec<ImportedName>,
    pub default: Option<SymbolId>,
    pub namespace: Option<SymbolId>,
    pub is_type_only: bool,
    pub is_side_effect: bool,
    pub span: Span,
}

/// Distinguishes the different shapes an export can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportKind {
    /// `export { a, b }` or `export const x = …`
    Named,
    /// `export default …`
    Default,
    /// `export { a, b } from './mod'`
    ReExportNamed { source: ModuleSpecifier },
    /// `export * from './mod'`
    ReExportWildcard { source: ModuleSpecifier },
    /// `export * as Foo from './mod'` — namespace re-export binding.
    ReExportNamespace {
        source: ModuleSpecifier,
        namespace: SymbolId,
    },
}

/// A single named binding inside an export clause.
///
/// For `export { foo as bar }`, `local` is `foo` and `exported` is `bar`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedName {
    pub local: SymbolId,
    pub exported: SymbolId,
}

/// A fully parsed export statement.
///
/// Captures the export kind, all exported names, and whether the export
/// is type-only (`export type { … }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRecord {
    pub kind: ExportKind,
    pub names: Vec<ExportedName>,
    pub is_type_only: bool,
    pub span: Span,
}

/// A dynamic `import()` call with a string-literal specifier.
///
/// Only string-literal arguments are captured; computed specifiers are ignored
/// because they cannot be statically resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicImportRecord {
    pub specifier: ModuleSpecifier,
    pub span: Span,
}

/// The kind of test-framework call (Jest/Vitest conventions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestCaseKind {
    Describe,
    It,
    Test,
}

/// A detected test case (`describe`, `it`, or `test` call).
///
/// Tracks which imported symbols appear inside the test callback so the
/// graph crate can determine which tests are affected by a given change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCaseRecord {
    pub kind: TestCaseKind,
    pub name: String,
    pub symbols_used: Vec<SymbolId>,
    pub span: Span,
}

/// The complete parse result for a single source file.
///
/// Produced by [`parse_typescript`](crate::typescript::parse_typescript) and
/// consumed by the graph crate to build the import DAG.
#[derive(Debug, Clone)]
pub struct ParsedFile {
    pub file_id: FileId,
    pub imports: Vec<ImportRecord>,
    pub exports: Vec<ExportRecord>,
    pub dynamic_imports: Vec<DynamicImportRecord>,
    pub test_cases: Vec<TestCaseRecord>,
}
