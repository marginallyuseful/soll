//! Affected-set computation from a set of changed files.
//!
//! Given a set of changed files and the import graph, computes the full
//! transitive closure of dependents. This determines which files, tests,
//! and entry points need to be re-checked after a change.

use std::collections::{HashMap, HashSet, VecDeque};

use filescope_core::{FileId, Interner, SymbolId};
use filescope_parser::types::{ParsedFile, TestCaseKind};

use crate::types::ImportGraph;

/// The result of an affected-set computation: all files transitively
/// depending on the set of changed files.
///
/// Includes both the directly changed files and all files that import
/// them (recursively through the reverse-dependency graph). Test files
/// are tracked separately for convenient filtering by downstream consumers.
#[derive(Debug)]
pub struct AffectedSet {
    /// All file ids in the affected set (changed files + transitive dependents).
    files: HashSet<FileId>,
    /// Subset of `files` that are test files.
    test_files: HashSet<FileId>,
}

/// A single test case within an affected test file, identified at symbol
/// granularity.
///
/// Enables the Jest adapter to run only the specific `describe`/`it`/`test`
/// blocks whose imports are affected, rather than the entire test file.
#[derive(Debug, Clone)]
pub struct AffectedTestCase {
    /// The file containing this test case.
    pub file_id: FileId,
    /// The name of the test case (e.g. the string passed to `it()` or `test()`).
    pub test_name: String,
    /// The kind of test block (describe, it, or test).
    pub kind: TestCaseKind,
    /// The symbols from the affected set that this test case depends on.
    pub affected_symbols: Vec<SymbolId>,
}

impl AffectedSet {
    /// Computes the affected set from both changed source files and changed external packages.
    ///
    /// Changed packages are resolved to source files via the `external_imported_by`
    /// reverse index, then the standard BFS propagation continues from those seed files.
    /// This ensures that any file importing a changed package (directly or transitively
    /// through other source files) is included in the result.
    ///
    /// Equivalent to [`compute`](AffectedSet::compute) when `changed_packages` is empty.
    pub fn compute_with_deps(
        changed_files: &[FileId],
        changed_packages: &HashSet<String>,
        graph: &ImportGraph,
    ) -> Self {
        // Resolve changed packages to source files.
        let mut seed_files: Vec<FileId> = changed_files.to_vec();
        for pkg_name in changed_packages {
            for &file_id in graph.files_importing_external(pkg_name) {
                seed_files.push(file_id);
            }
        }
        // Reuse the standard BFS from the combined seed set.
        Self::compute(&seed_files, graph)
    }

    /// Computes the affected set from a set of changed file ids.
    ///
    /// Uses BFS on the reverse (imported_by) index to find all transitive
    /// dependents. The changed files themselves are always included in the
    /// result, even if they are not in the graph (e.g. new files).
    pub fn compute(changed: &[FileId], graph: &ImportGraph) -> Self {
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        // Seed with all changed files.
        for &file_id in changed {
            if visited.insert(file_id) {
                queue.push_back(file_id);
            }
        }

        // BFS over the reverse index.
        while let Some(current) = queue.pop_front() {
            for edge in graph.imported_by(current) {
                if visited.insert(edge.from) {
                    queue.push_back(edge.from);
                }
            }
        }

        // Partition into all files and test files.
        let mut test_files = HashSet::new();
        for &file_id in &visited {
            if let Some(node) = graph.node(file_id) {
                if node.is_test_file {
                    test_files.insert(file_id);
                }
            }
        }

        Self {
            files: visited,
            test_files,
        }
    }

    /// Returns all affected files (changed files + transitive dependents).
    pub fn all_files(&self) -> &HashSet<FileId> {
        &self.files
    }

    /// Returns only the affected test files.
    pub fn test_files(&self) -> &HashSet<FileId> {
        &self.test_files
    }

    /// Returns `true` if the given file is in the affected set.
    pub fn is_affected(&self, file_id: FileId) -> bool {
        self.files.contains(&file_id)
    }

    /// Computes affected test cases at symbol granularity.
    ///
    /// For each affected test file, checks which test cases reference symbols
    /// that are imported from affected (non-test) files. A test case is
    /// included if any of its `symbols_used` appear on an import edge from
    /// the test file to an affected file.
    pub fn affected_test_cases(
        &self,
        parsed_files: &HashMap<FileId, ParsedFile>,
        graph: &ImportGraph,
        _interner: &Interner,
    ) -> Vec<AffectedTestCase> {
        let mut result = Vec::new();

        for &test_file_id in &self.test_files {
            let parsed = match parsed_files.get(&test_file_id) {
                Some(p) => p,
                None => continue,
            };

            // Collect symbols imported from affected files via this test file's edges.
            let mut affected_import_symbols: HashSet<SymbolId> = HashSet::new();
            for edge in graph.imports(test_file_id) {
                if self.is_affected(edge.to) {
                    affected_import_symbols.extend(&edge.symbols);
                }
            }

            // Match test cases against affected symbols.
            for test_case in &parsed.test_cases {
                let matching: Vec<SymbolId> = test_case
                    .symbols_used
                    .iter()
                    .filter(|s| affected_import_symbols.contains(s))
                    .copied()
                    .collect();

                if !matching.is_empty() {
                    result.push(AffectedTestCase {
                        file_id: test_file_id,
                        test_name: test_case.name.clone(),
                        kind: test_case.kind,
                        affected_symbols: matching,
                    });
                }
            }
        }

        result
    }
}
