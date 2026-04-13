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

/// A virtual sub-file node produced by parsers that split one source file
/// into multiple graph nodes (e.g., GitHub Actions workflow jobs).
///
/// Each `VirtualNode` becomes its own `FileNode` in the import graph. The
/// parent file does not get a node — only its virtual children do.
#[derive(Debug, Clone)]
pub struct VirtualNode {
    /// Root-relative virtual path with fragment separator (e.g.,
    /// `.github/workflows/ci.yml#build-cli`).
    pub path: String,
    /// Import records extracted from this virtual node's scope.
    pub imports: Vec<ImportRecord>,
    /// Export records (typically empty for CI job nodes).
    pub exports: Vec<ExportRecord>,
    /// Dynamic import records (typically empty for CI job nodes).
    pub dynamic_imports: Vec<DynamicImportRecord>,
    /// Node-level annotations (e.g., `gha.job` for CI job metadata).
    pub annotations: Annotations,
    /// Canonical bytes used for content-hash computation during structural diff.
    /// Includes the job's YAML subtree plus workflow-level shared keys.
    pub content_hash_input: Vec<u8>,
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
    pub dynamic_imports: Vec<DynamicImportRecord>,
    /// Language-specific metadata attached to this file during parsing.
    ///
    /// Consumers read typed values via [`Annotations::get`]. Unknown keys are
    /// silently ignored, so parsers can add new keys without breaking consumers.
    pub annotations: Annotations,
    /// Virtual sub-file nodes. Non-empty only for file types that produce
    /// multiple graph nodes from a single source file (e.g., GHA workflow
    /// jobs). When non-empty, the file itself does NOT get a graph node —
    /// only the virtual nodes do.
    pub virtual_nodes: Vec<VirtualNode>,
}
