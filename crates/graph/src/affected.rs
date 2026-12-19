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

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};

use soll_core::{FileId, SymbolId};

use crate::reducer::builtins::barrel_classifier::BARREL;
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

impl BFSConstraint {
    fn width(&self) -> u8 {
        match self {
            BFSConstraint::BarrelNamed(_) => 0,
            BFSConstraint::FromNonBarrel => 1,
            BFSConstraint::BarrelUnconditional => 2,
        }
    }

    fn widen(&mut self, offer: BFSConstraint) -> bool {
        match (&mut *self, offer) {
            (BFSConstraint::BarrelNamed(symbols), BFSConstraint::BarrelNamed(offered)) => {
                let known = symbols.len();
                symbols.extend(offered);
                symbols.len() > known
            }
            (current, offer) if offer.width() > current.width() => {
                *current = offer;
                true
            }
            _ => false,
        }
    }
}

/// The result of an affected-set computation: all files transitively
/// depending on the set of changed files.
///
/// Includes both the directly changed files and all files that import
/// them (recursively through the reverse-dependency graph).
#[derive(Debug)]
pub struct AffectedSet {
    /// Flat set of all affected file ids (changed files + transitive dependents).
    ///
    /// Derived from the BFS visited map's keys. Kept as a `HashSet` so that
    /// `all_files()` can return a `&HashSet<FileId>` reference and callers can
    /// use `.contains()`, `.len()`, and `.is_empty()` without collecting.
    files: HashSet<FileId>,
}

fn in_bazel_package(
    path: &str,
    package_dir: &str,
    is_package_root: &mut dyn FnMut(&str) -> bool,
) -> bool {
    if !package_dir.is_empty() && !path.starts_with(&format!("{package_dir}/")) {
        return false;
    }
    let mut directory = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    while directory != package_dir {
        if is_package_root(directory) {
            return false;
        }
        directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    true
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
    /// Propagates on the reverse (imported_by) index until no file widens its
    /// [`BFSConstraint`]. When propagating through barrel nodes, performs
    /// symbol-level filtering: only importers that consumed a symbol tracing
    /// back to the changed file are reached. Star re-exports (empty symbol vec
    /// on an edge) collapse to unconditional propagation. Non-barrel nodes
    /// always propagate unconditionally.
    ///
    /// Each reached node has the widest [`BFSConstraint`] of all the ways it
    /// is reached, so the result does not depend on the order of `changed`
    /// or on the order of the graph edges:
    /// - `BarrelNamed(syms)` — only these symbols flow through this node
    /// - `FromNonBarrel` — compute forward-edge symbols when processing as barrel
    /// - `BarrelUnconditional` — star-export collapse; always propagate unconditionally
    pub fn compute(changed: &[FileId], graph: &ImportGraph) -> Self {
        let mut propagation = Propagation {
            graph,
            seeds: changed.iter().copied().collect(),
            reached: HashMap::new(),
            queue: VecDeque::new(),
            queued: HashSet::new(),
        };

        // Seed with all changed files — treated as non-barrel origin.
        for &file_id in changed {
            propagation.reach(file_id, BFSConstraint::FromNonBarrel);
        }

        while let Some(current) = propagation.queue.pop_front() {
            propagation.queued.remove(&current);
            propagation.propagate_from(current);
        }

        Self {
            files: propagation.reached.into_keys().collect(),
        }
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

            let symbols: Vec<SymbolId> = edge
                .symbol_flow
                .as_ref()
                .map(|f| f.names.clone())
                .unwrap_or_default();

            if symbols.is_empty() {
                // Star re-export or file-level → unconditional.
                return None;
            }

            if matches!(target_constraint, BFSConstraint::BarrelUnconditional) {
                // Target was barrel-unconditionally reached — treat as wildcard.
                return None;
            }

            result.extend(&symbols);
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

    /// Returns `true` if the given file is in the affected set.
    pub fn is_affected(&self, file_id: FileId) -> bool {
        self.files.contains(&file_id)
    }

    /// Merges `extra` file ids into this affected set in place.
    ///
    /// Used by the conservative-deopt path (F-1): when a dependency-manifest
    /// change cannot be diffed precisely, its package/workspace scope is
    /// resolved to a set of file ids and unioned in here so the manifest
    /// change is never left with an empty (silently pruned) affected set.
    pub fn union_extend(&mut self, extra: impl IntoIterator<Item = FileId>) {
        self.files.extend(extra);
    }

    /// Applies conservative-deopt records to this affected set.
    ///
    /// For each Deopt, resolves its scope to a set of seed file ids (all files
    /// for Workspace scope, or files whose path starts with the package prefix
    /// for Package scope), propagates those seeds through the reverse-dependency
    /// graph via BFS (using [`compute`](AffectedSet::compute)), and unions the
    /// full closure into this set. This ensures that package-scope deopts correctly
    /// propagate to external importers — a dependency-manifest change in
    /// `packages/foo/package.json` affects not just foo's files, but also any file
    /// outside foo that imports foo (e.g. `packages/bar/consumer.ts`). Without
    /// propagation, cross-package dependents would be incorrectly pruned,
    /// reintroducing the false-negative F-1 forbids.
    ///
    /// For Workspace scope, seeding all nodes and running BFS yields all files
    /// (same result as verbatim union), so behavior there is unchanged.
    ///
    /// Centralizes deopt-scope resolution so every caller (CLI, napi) applies
    /// deopts identically.
    pub fn apply_deopts(&mut self, graph: &ImportGraph, deopts: &[soll_lockfile::manifest::Deopt]) {
        self.apply_deopts_with_packages(graph, deopts, &|_| false);
    }

    /// Like [`apply_deopts`](AffectedSet::apply_deopts), and resolves
    /// `BazelPackage` scopes exactly.
    ///
    /// `is_package_root` receives a root-relative directory and returns
    /// `true` iff it has its own `BUILD` or `BUILD.bazel`. A file belongs to
    /// the changed Bazel package only when no directory between the package
    /// root (exclusive) and the file is itself a package root. The graph has
    /// no knowledge of build files on disk, so the caller supplies this
    /// predicate; `apply_deopts` passes one that never matches, which
    /// over-selects nested packages and stays sound.
    pub fn apply_deopts_with_packages(
        &mut self,
        graph: &ImportGraph,
        deopts: &[soll_lockfile::manifest::Deopt],
        is_package_root: &dyn Fn(&str) -> bool,
    ) {
        let mut package_root_cache: HashMap<String, bool> = HashMap::new();
        for deopt in deopts {
            let seeds: Vec<FileId> = match &deopt.scope {
                soll_lockfile::manifest::DeoptScope::BazelPackage(dir) => graph
                    .nodes()
                    .filter(|n| {
                        in_bazel_package(n.path.as_str(), dir, &mut |candidate| {
                            *package_root_cache
                                .entry(candidate.to_string())
                                .or_insert_with(|| is_package_root(candidate))
                        })
                    })
                    .map(|n| n.file_id)
                    .collect(),
                soll_lockfile::manifest::DeoptScope::Workspace => {
                    graph.nodes().map(|n| n.file_id).collect()
                }
                soll_lockfile::manifest::DeoptScope::Package(prefix) => {
                    let prefix_with_slash = format!("{prefix}/");
                    graph
                        .nodes()
                        .filter(|n| n.path.as_str().starts_with(&prefix_with_slash))
                        .map(|n| n.file_id)
                        .collect()
                }
            };
            let closure = Self::compute(&seeds, graph);
            self.union_extend(closure.all_files().iter().copied());
        }
    }
}

struct Propagation<'graph> {
    graph: &'graph ImportGraph,
    seeds: HashSet<FileId>,
    reached: HashMap<FileId, BFSConstraint>,
    queue: VecDeque<FileId>,
    queued: HashSet<FileId>,
}

impl Propagation<'_> {
    fn is_barrel(&self, file_id: FileId) -> bool {
        self.graph
            .node(file_id)
            .is_some_and(|n| n.annotations.get(&BARREL).is_some())
    }

    fn enqueue(&mut self, file_id: FileId) {
        if self.queued.insert(file_id) {
            self.queue.push_back(file_id);
        }
    }

    fn reach(&mut self, file_id: FileId, offer: BFSConstraint) {
        let (first_visit, widened) = match self.reached.entry(file_id) {
            Entry::Vacant(slot) => {
                slot.insert(offer);
                (true, true)
            }
            Entry::Occupied(mut slot) => (false, slot.get_mut().widen(offer)),
        };
        if !widened {
            return;
        }
        if first_visit || self.is_barrel(file_id) {
            self.enqueue(file_id);
        }
        let graph = self.graph;
        for edge in graph.imported_by(file_id) {
            if self.reached.contains_key(&edge.from) && self.is_barrel(edge.from) {
                self.enqueue(edge.from);
            }
        }
    }

    fn propagate_from(&mut self, current: FileId) {
        let graph = self.graph;
        if !self.is_barrel(current) {
            // Non-barrel: propagate unconditionally to all importers.
            for edge in graph.imported_by(current) {
                self.reach(edge.from, BFSConstraint::FromNonBarrel);
            }
            return;
        }

        // Barrel: perform symbol-level filtering.
        let constraint = &self.reached[&current];

        // Unconditional propagation when:
        // - The barrel was reached via a star-export collapse (BarrelUnconditional).
        // - The barrel is a seed file (directly changed) — its re-export structure
        //   may have changed, so all importers must be re-checked.
        if matches!(constraint, BFSConstraint::BarrelUnconditional) || self.seeds.contains(&current)
        {
            for edge in graph.imported_by(current) {
                self.reach(edge.from, BFSConstraint::BarrelUnconditional);
            }
            return;
        }

        // FromNonBarrel or BarrelNamed: compute forward-edge symbols.
        //
        // Step 1: which symbols flow from affected files through this barrel?
        // `None` = wildcard (star export to an affected file) → unconditional.
        let forward_syms: Option<HashSet<SymbolId>> =
            AffectedSet::barrel_forward_symbols(current, &self.reached, graph);

        // Step 2: narrow by the barrel's own constraint.
        let propagated: Option<HashSet<SymbolId>> =
            AffectedSet::narrow_propagated(constraint, forward_syms);

        // Step 3: reach each importer based on their edge symbols vs propagated.
        for edge in graph.imported_by(current) {
            let edge_symbols: Vec<SymbolId> = edge
                .symbol_flow
                .as_ref()
                .map(|f| f.names.clone())
                .unwrap_or_default();
            if let Some(importer_constraint) =
                AffectedSet::importer_constraint(&propagated, &edge_symbols)
            {
                self.reach(edge.from, importer_constraint);
            }
        }
    }
}
