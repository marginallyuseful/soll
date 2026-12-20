use soll_core::{Annotations, FileId, ModuleSpecifier, Span, SymbolId};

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
    pub all_specifiers_type: bool,
    pub is_side_effect: bool,
    /// Whether this import came from a dynamic `import()` expression.
    ///
    /// Dynamic imports have no named bindings: `names` is empty, `default`
    /// and `namespace` are `None`, `is_type_only` and `is_side_effect` are
    /// `false`. The pipeline uses this flag to select `EdgeKind::Dynamic`
    /// when creating graph edges.
    pub is_dynamic: bool,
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
    pub all_specifiers_type: bool,
    pub span: Span,
}

/// The complete parse result for a single source file.
///
/// Produced by [`parse_typescript`](crate::typescript::parse_typescript) and
/// consumed by the graph crate to build the import DAG.
///
/// The `annotations` bag carries language-specific metadata that does not fit
/// the import/export model. For example, the Kotlin parser stores the package
/// declaration under the `"kotlin.package"` key so the graph crate can record
/// the package without knowing Kotlin semantics.
#[derive(Debug, Clone)]
pub struct ParsedFile {
    pub file_id: FileId,
    pub imports: Vec<ImportRecord>,
    pub exports: Vec<ExportRecord>,
    /// Language-specific metadata attached to this file during parsing.
    ///
    /// Consumers read typed values via [`Annotations::get`]. Unknown keys are
    /// silently ignored, so parsers can add new keys without breaking consumers.
    pub annotations: Annotations,
}
