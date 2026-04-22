//! PHP namespace index for declaration-based module resolution.
//!
//! Builds a fully-qualified-name → (`FileId`, path) map from PHP fact
//! annotations. Two indexing strategies are combined:
//!
//! 1. **Convention-based**: `namespace\filename_stem` → file_id.
//!    For a file `src/Models/User.php` with namespace `App\Models`, the key
//!    `App\Models\User` is inserted automatically.
//!
//! 2. **Declaration-based**: `namespace\decl_name` → file_id.
//!    When a `"php.declarations"` annotation is present, each declaration name
//!    is also inserted. This covers functions and constants (which have no
//!    filename-stem convention) and classes whose name differs from the stem.
//!
//! Files without a `"php.namespace"` annotation are skipped entirely.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use soll_core::ids::FileId;
use soll_facts::custom::php_exports::{PhpDeclaration, PHP_DECLARATIONS};
use soll_facts::types::FactsMap;
use soll_parser::php::PHP_NAMESPACE;

/// An indexed entry pairing a [`FileId`] with its workspace-relative path.
///
/// Stored per fully-qualified name so that the resolver can return both
/// the interned identifier and the path without a second lookup.
#[derive(Debug, Clone)]
struct IndexEntry {
    /// Interned identifier for the file.
    file_id: FileId,
    /// Workspace-root-relative path string, stored as a [`PathBuf`] for easy
    /// conversion into [`ResolvedModule::Source`].
    path: PathBuf,
}

/// Index of PHP declarations for namespace-based resolution.
///
/// Maps fully-qualified names to [`FileId`]s and paths using two sources:
/// 1. Convention-based: `namespace\filename_stem` (e.g. `App\Models` namespace
///    in `User.php` → `App\Models\User`)
/// 2. Declaration-based: `php.declarations` annotations (for functions,
///    constants, and classes whose name differs from the filename stem)
///
/// # Construction
///
/// Build from a [`FactsMap`] after all PHP facts have been extracted:
///
/// ```ignore
/// let index = PhpNamespaceIndex::build(&facts);
/// if let Some(file_id) = index.resolve("App\\Models\\User") {
///     // use file_id
/// }
/// ```
#[derive(Debug)]
pub struct PhpNamespaceIndex {
    /// Maps fully-qualified PHP names (backslash-separated) to index entries.
    ///
    /// A single file may appear under multiple keys (e.g. the convention
    /// key for the class that matches the filename stem, plus additional
    /// declaration keys for functions in the same file).
    entries: HashMap<String, IndexEntry>,
}

impl PhpNamespaceIndex {
    /// Builds the index from all PHP files in `facts`.
    ///
    /// For each file with a `php.namespace` annotation:
    /// 1. Insert `namespace\filename_stem` → file_id (convention-based; for
    ///    empty namespace, just `stem`)
    /// 2. If `php.declarations` annotation exists, insert `namespace\decl_name`
    ///    → file_id for each declaration (for empty namespace, just `name`)
    pub fn build(facts: &FactsMap) -> Self {
        let mut entries: HashMap<String, IndexEntry> = HashMap::new();

        for (_file_id, fact) in facts.iter() {
            let Some(namespace) = fact.annotations.get(&PHP_NAMESPACE) else {
                continue;
            };

            // Derive the convention key from the file's stem (basename without extension).
            let stem = Path::new(fact.path.as_str())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");

            let file_path = PathBuf::from(fact.path.as_str());

            let convention_key = build_qualified_name(&namespace, stem);
            entries.insert(
                convention_key,
                IndexEntry {
                    file_id: fact.file_id,
                    path: file_path.clone(),
                },
            );

            // Add declaration-based keys if the annotation is present.
            let declarations: Option<Vec<PhpDeclaration>> = fact.annotations.get(&PHP_DECLARATIONS);
            if let Some(decls) = declarations {
                for decl in decls {
                    let decl_key = build_qualified_name(&namespace, &decl.name);
                    entries.insert(
                        decl_key,
                        IndexEntry {
                            file_id: fact.file_id,
                            path: file_path.clone(),
                        },
                    );
                }
            }
        }

        Self { entries }
    }

    /// Looks up a fully-qualified PHP name and returns the [`FileId`] if found.
    ///
    /// The `qualified_name` should use backslash as the namespace separator
    /// (e.g. `"App\\Models\\User"`). Returns `None` when the name is not in
    /// the index.
    pub fn resolve(&self, qualified_name: &str) -> Option<FileId> {
        self.entries.get(qualified_name).map(|e| e.file_id)
    }

    /// Looks up a fully-qualified PHP name and returns `(FileId, PathBuf)` if found.
    ///
    /// Combines the `file_id` and `path` into a single call to avoid two
    /// HashMap lookups in the resolver. Returns `None` when the name is absent.
    pub fn resolve_with_path(&self, qualified_name: &str) -> Option<(FileId, PathBuf)> {
        self.entries
            .get(qualified_name)
            .map(|e| (e.file_id, e.path.clone()))
    }

    /// Returns the total number of indexed entries.
    ///
    /// Each convention key and each declaration key counts as one entry. A
    /// single file may contribute multiple entries (one per declaration plus
    /// the convention entry).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the index contains no entries.
    ///
    /// Equivalent to `self.len() == 0`. Provided for idiomatic Rust usage
    /// and to satisfy `clippy::len_without_is_empty`.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Builds a fully-qualified name from a namespace and a simple name.
///
/// When the namespace is non-empty, the result is `namespace\name`.
/// When the namespace is empty (global namespace), the result is just `name`.
fn build_qualified_name(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else {
        format!("{}\\{}", namespace, name)
    }
}
