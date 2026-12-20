//! Optional declaration index for Kotlin codebases.
//!
//! Builds a `(package, name) → FileId` index from `kotlin.package` and
//! `kotlin.declarations` annotations in the [`FactsMap`]. This enables precise
//! resolution when the single-declaration-per-file convention does not hold
//! (e.g., multiple public classes in one file, or file names that don't match
//! the primary declaration).
//!
//! # When to use
//!
//! The default [`KotlinResolver`](crate::kotlin::KotlinResolver) uses
//! convention-based resolution (file name = class name). When diagnostics
//! indicate frequent convention violations, enable the declaration index as
//! an alternative resolution source.
//!
//! # Internal visibility
//!
//! Kotlin's `internal` visibility modifier restricts a declaration to its
//! owning Gradle/Maven module. The index tracks each declaration's owning
//! module (derived from the file path and [`WorkspaceTopology`]) and enforces
//! visibility when a `from_module` context is provided to [`resolve`](KotlinDeclarationIndex::resolve).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::ids::FileId;
use soll_core::workspace::WorkspaceTopology;
use soll_facts::types::FactsMap;
use soll_parser::kotlin::KOTLIN_PACKAGE;

/// Typed annotation key for Kotlin top-level declarations.
///
/// The value is a `Vec<KotlinDeclaration>` listing all indexable declarations
/// in the file. Only set on files that have been processed by the Kotlin
/// declaration collector.
pub const KOTLIN_DECLARATIONS: AnnotationKey<Vec<KotlinDeclaration>> =
    AnnotationKey::new("kotlin.declarations", TypeTag::VecKotlinDeclaration);

/// A single top-level Kotlin declaration extracted from a source file.
///
/// Produced by the Kotlin parser and stored in the `"kotlin.declarations"`
/// annotation as a `Vec<KotlinDeclaration>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KotlinDeclaration {
    /// The simple name of the declaration (e.g. `"UserService"`, `"main"`).
    pub name: String,
    /// The visibility modifier of the declaration.
    pub visibility: Visibility,
}

impl soll_core::annotations::OrderedPayload for KotlinDeclaration {}

impl KotlinDeclaration {
    /// Creates a new declaration with the given name and visibility.
    pub fn new(name: &str, visibility: Visibility) -> Self {
        Self {
            name: name.to_string(),
            visibility,
        }
    }
}

/// Kotlin visibility modifiers relevant to cross-module resolution.
///
/// Only `Public` and `Internal` are tracked. `Private` and `Protected`
/// declarations are not indexed because they are not importable from
/// other files.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Visibility {
    /// Visible everywhere. Default in Kotlin.
    Public,
    /// Visible only within the same Gradle/Maven module.
    Internal,
}

/// An indexed entry in the declaration index.
#[derive(Debug, Clone)]
struct IndexEntry {
    /// The file containing this declaration.
    file_id: FileId,
    /// The visibility of this declaration.
    visibility: Visibility,
    /// The owning module name (from WorkspaceTopology), if determinable.
    owning_module: Option<String>,
}

/// Index of Kotlin declarations for precise cross-file resolution.
///
/// Maps `(package, name)` pairs to [`FileId`]s, enabling resolution of
/// imports in codebases that don't follow the single-declaration-per-file
/// convention. Respects `internal` visibility scoping per Gradle/Maven module.
///
/// # Construction
///
/// Build from a [`FactsMap`] and [`WorkspaceTopology`]:
///
/// ```ignore
/// let index = KotlinDeclarationIndex::build(&facts, &topology);
/// let file_id = index.resolve("com.example", "UserService", None);
/// ```
#[derive(Debug)]
pub struct KotlinDeclarationIndex {
    /// Maps (package, declaration_name) to the index entry.
    entries: HashMap<(String, String), IndexEntry>,
}

impl KotlinDeclarationIndex {
    /// Builds the declaration index from all Kotlin files in `facts`.
    ///
    /// Iterates every `FileFact`, reads `kotlin.package` and
    /// `kotlin.declarations` annotations, and inserts each declaration
    /// into the index. Module ownership is derived by matching the file
    /// path against [`WorkspaceTopology`] packages.
    ///
    /// Files without a `kotlin.declarations` annotation are skipped (they
    /// rely on convention-based resolution).
    pub fn build(facts: &FactsMap, topology: &WorkspaceTopology) -> Self {
        let mut entries = HashMap::new();

        for (_file_id, fact) in facts.iter() {
            let Some(package) = fact.annotations.get(&KOTLIN_PACKAGE) else {
                continue;
            };

            let Some(declarations) = fact.annotations.get(&KOTLIN_DECLARATIONS) else {
                continue;
            };

            // Determine owning module from file path and topology.
            let owning_module = find_owning_module(&fact.path, topology);

            for decl in declarations {
                entries.insert(
                    (package.clone(), decl.name.clone()),
                    IndexEntry {
                        file_id: fact.file_id,
                        visibility: decl.visibility,
                        owning_module: owning_module.clone(),
                    },
                );
            }
        }

        Self { entries }
    }

    /// Resolves a fully-qualified Kotlin declaration by package and name.
    ///
    /// When `from_module` is `Some`, `internal` declarations are only visible
    /// if they belong to the same module. When `from_module` is `None`,
    /// visibility is not enforced (single-module projects or unknown context).
    ///
    /// Returns `None` if the declaration is not indexed or not visible.
    pub fn resolve(&self, package: &str, name: &str, from_module: Option<&str>) -> Option<FileId> {
        let entry = self.entries.get(&(package.to_string(), name.to_string()))?;

        // Enforce internal visibility when module context is available.
        if entry.visibility == Visibility::Internal {
            if let Some(from) = from_module {
                if let Some(ref owning) = entry.owning_module {
                    if from != owning {
                        return None;
                    }
                }
            }
        }

        Some(entry.file_id)
    }

    /// Returns the total number of indexed declarations.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the index contains no declarations.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Finds which workspace module owns a file based on its path.
///
/// Matches the file's root-relative path against each package's path prefix
/// in the topology. The longest matching prefix wins (most specific module).
/// Returns `None` for single-module projects or files outside any module.
fn find_owning_module(
    file_path: &soll_core::path::RootRelativePath,
    topology: &WorkspaceTopology,
) -> Option<String> {
    let path_str = file_path.as_str();
    let mut best_match: Option<(&str, usize)> = None;

    for pkg in topology.packages() {
        let pkg_path = pkg.path.to_string_lossy();
        if pkg_path == "." {
            continue;
        }
        if path_str.starts_with(pkg_path.as_ref()) {
            let prefix_len = pkg_path.len();
            if best_match.is_none() || prefix_len > best_match.unwrap().1 {
                best_match = Some((&pkg.name, prefix_len));
            }
        }
    }

    best_match.map(|(name, _)| name.to_string())
}
