//! Affected-set computation from a set of changed files.
//!
//! Given a set of changed files and the import graph, computes the full
//! transitive closure of dependents. This determines which files, tests,
//! and entry points need to be re-checked after a change.
//!
//! When a changed file is a barrel (or is reached through a barrel), the BFS
//! performs symbol-level filtering: only importers that consumed a symbol that
//! traces back to the changed file are enqueued. Star re-exports (empty symbol
//! vec on an edge) collapse to unconditional propagation.

use std::collections::{HashMap, HashSet, VecDeque};

use filescope_core::{FileId, Interner, SymbolId};
use filescope_parser::types::{ParsedFile, TestCaseKind};

use crate::types::ImportGraph;

/// How a file was reached during the BFS.
///
/// Tracking this per-file allows the BFS to make correct propagation
/// decisions when that file is itself a barrel: files reached via a barrel
/// star-export collapse propagate unconditionally regardless of forward edges,
/// while files reached via named exports or non-barrel propagation are filtered
/// by their forward-edge symbols.
#[derive(Debug, Clone)]
enum BFSConstraint {
    /// File was reached from a non-barrel source (direct change or non-barrel import).
    ///
    /// When this barrel is later processed, its propagation is determined by the
    /// symbols on its forward edges to other affected files.
    FromNonBarrel,
    /// File was reached via a barrel that had a wildcard/star re-export —
    /// unconditional propagation applies regardless of forward-edge symbols.
    BarrelUnconditional,
    /// File was reached via a barrel with only named re-exports.
    ///
    /// Only these specific symbols are considered "changed" through this node.
    BarrelNamed(HashSet<SymbolId>),
}

/// The result of an affected-set computation: all files transitively
/// depending on the set of changed files.
///
/// Includes both the directly changed files and all files that import
/// them (recursively through the reverse-dependency graph). Test files
/// are tracked separately for convenient filtering by downstream consumers.
#[derive(Debug)]
pub struct AffectedSet {
    /// Flat set of all affected file ids (changed files + transitive dependents).
    ///
    /// Derived from the BFS visited map's keys. Kept as a `HashSet` so that
    /// `all_files()` can return a `&HashSet<FileId>` reference and callers can
    /// use `.contains()`, `.len()`, and `.is_empty()` without collecting.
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
    /// Uses BFS on the reverse (imported_by) index. When propagating through
    /// barrel nodes, performs symbol-level filtering: only importers that
    /// consumed a symbol tracing back to the changed file are enqueued.
    /// Star re-exports (empty symbol vec on an edge) collapse to unconditional
    /// propagation. Non-barrel nodes always propagate unconditionally.
    ///
    /// Each node in the BFS is tagged with a [`BFSConstraint`] indicating how
    /// it was reached:
    /// - `FromNonBarrel` — compute forward-edge symbols when processing as barrel
    /// - `BarrelUnconditional` — star-export collapse; always propagate unconditionally
    /// - `BarrelNamed(syms)` — only these symbols flow through this node
    pub fn compute(changed: &[FileId], graph: &ImportGraph) -> Self {
        // visited maps each affected file to how it was reached.
        let mut visited: HashMap<FileId, BFSConstraint> = HashMap::new();
        let mut queue: VecDeque<FileId> = VecDeque::new();

        // Track seed files so directly-changed barrels propagate unconditionally.
        let seed_set: HashSet<FileId> = changed.iter().copied().collect();

        // Seed with all changed files — treated as non-barrel origin.
        for &file_id in changed {
            if let std::collections::hash_map::Entry::Vacant(e) = visited.entry(file_id) {
                e.insert(BFSConstraint::FromNonBarrel);
                queue.push_back(file_id);
            }
        }

        // BFS over the reverse index.
        while let Some(current) = queue.pop_front() {
            let is_barrel = graph.node(current).is_some_and(|n| n.is_barrel);

            if !is_barrel {
                // Non-barrel: propagate unconditionally to all importers.
                for edge in graph.imported_by(current) {
                    if let std::collections::hash_map::Entry::Vacant(e) = visited.entry(edge.from) {
                        e.insert(BFSConstraint::FromNonBarrel);
                        queue.push_back(edge.from);
                    }
                }
            } else {
                // Barrel: perform symbol-level filtering.
                let constraint = visited.get(&current).expect("current is in visited");

                // Unconditional propagation when:
                // - The barrel was reached via a star-export collapse (BarrelUnconditional).
                // - The barrel is a seed file (directly changed) — its re-export structure
                //   may have changed, so all importers must be re-checked.
                if matches!(constraint, BFSConstraint::BarrelUnconditional)
                    || seed_set.contains(&current)
                {
                    for edge in graph.imported_by(current) {
                        if let std::collections::hash_map::Entry::Vacant(e) =
                            visited.entry(edge.from)
                        {
                            e.insert(BFSConstraint::BarrelUnconditional);
                            queue.push_back(edge.from);
                        }
                    }
                    continue;
                }

                // FromNonBarrel or BarrelNamed: compute forward-edge symbols.
                //
                // Step 1: which symbols flow from affected files through this barrel?
                // `None` = wildcard (star export to an affected file) → unconditional.
                let forward_syms: Option<HashSet<SymbolId>> =
                    Self::barrel_forward_symbols(current, &visited, graph);

                // Step 2: narrow by the barrel's own constraint.
                let propagated: Option<HashSet<SymbolId>> =
                    Self::narrow_propagated(constraint, forward_syms);

                // Step 3: enqueue each importer based on their edge symbols vs propagated.
                for edge in graph.imported_by(current) {
                    let importer = edge.from;
                    if visited.contains_key(&importer) {
                        continue;
                    }

                    if let Some(importer_constraint) =
                        Self::importer_constraint(&propagated, &edge.symbols)
                    {
                        visited.insert(importer, importer_constraint);
                        queue.push_back(importer);
                    }
                }
            }
        }

        // Partition into all files and test files.
        let mut test_files = HashSet::new();
        for &file_id in visited.keys() {
            if let Some(node) = graph.node(file_id) {
                if node.is_test_file {
                    test_files.insert(file_id);
                }
            }
        }

        let files: HashSet<FileId> = visited.into_keys().collect();

        Self { files, test_files }
    }

    /// Computes the set of symbols "flowing" from affected files through a barrel's
    /// forward (re-export) edges.
    ///
    /// Scans all forward edges from `barrel` to files already in `visited`.
    /// Returns `None` (unconditional/wildcard) if any such edge:
    /// 1. Has empty symbols (star/wildcard re-export).
    /// 2. Points to a target that was itself reached via `BarrelUnconditional`
    ///    (we cannot know which of that barrel's symbols changed, so we conservatively
    ///    treat the re-export as a wildcard).
    ///
    /// Returns `Some(syms)` — the union of symbols on matching forward edges — otherwise.
    /// Returns `Some({})` (empty) if no forward edge points to an affected file.
    fn barrel_forward_symbols(
        barrel: FileId,
        visited: &HashMap<FileId, BFSConstraint>,
        graph: &ImportGraph,
    ) -> Option<HashSet<SymbolId>> {
        let mut result: HashSet<SymbolId> = HashSet::new();

        for edge in graph.imports(barrel) {
            let target_constraint = match visited.get(&edge.to) {
                None => continue, // Target not in visited — not an affected file.
                Some(c) => c,
            };

            if edge.symbols.is_empty() {
                // Star re-export → unconditional.
                return None;
            }

            if matches!(target_constraint, BFSConstraint::BarrelUnconditional) {
                // Target was barrel-unconditionally reached — treat as wildcard.
                return None;
            }

            result.extend(&edge.symbols);
        }

        Some(result)
    }

    /// Narrows `forward_syms` by the barrel's own [`BFSConstraint`].
    ///
    /// - `FromNonBarrel`: use `forward_syms` as-is (no prior narrowing).
    /// - `BarrelNamed(syms)`: intersect `syms` with `forward_syms`.
    ///   If `forward_syms` is `None` (wildcard), returns `None`.
    /// - `BarrelUnconditional`: handled before calling this function.
    fn narrow_propagated(
        constraint: &BFSConstraint,
        forward_syms: Option<HashSet<SymbolId>>,
    ) -> Option<HashSet<SymbolId>> {
        match constraint {
            BFSConstraint::FromNonBarrel | BFSConstraint::BarrelUnconditional => forward_syms,
            BFSConstraint::BarrelNamed(own_syms) => {
                forward_syms.map(|syms| own_syms.intersection(&syms).copied().collect())
            }
        }
    }

    /// Determines the [`BFSConstraint`] to assign to an importer when propagating
    /// through a barrel, or `None` if the importer should not be enqueued.
    ///
    /// - `propagated = None` (wildcard): importer is enqueued as `BarrelUnconditional`.
    /// - `propagated = Some(syms)`: intersect `syms` with `edge_symbols`.
    ///   - Empty intersection → `None` (skip).
    ///   - Non-empty intersection → `Some(BarrelNamed(intersection))`.
    ///   - Empty `edge_symbols` (wildcard importer edge) → `Some(BarrelUnconditional)` if
    ///     `syms` is non-empty.
    fn importer_constraint(
        propagated: &Option<HashSet<SymbolId>>,
        edge_symbols: &[SymbolId],
    ) -> Option<BFSConstraint> {
        match propagated {
            None => Some(BFSConstraint::BarrelUnconditional),
            Some(syms) => {
                if edge_symbols.is_empty() {
                    // Importer has a wildcard edge — if anything propagates, enqueue unconditionally.
                    if syms.is_empty() {
                        None
                    } else {
                        Some(BFSConstraint::BarrelUnconditional)
                    }
                } else {
                    // Named import — intersect with propagated symbols.
                    let intersection: HashSet<SymbolId> = edge_symbols
                        .iter()
                        .filter(|s| syms.contains(s))
                        .copied()
                        .collect();
                    if intersection.is_empty() {
                        None
                    } else {
                        Some(BFSConstraint::BarrelNamed(intersection))
                    }
                }
            }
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
