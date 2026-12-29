//! Affected-set computation from a set of changed files.
//!
//! Given a set of changed files and the import graph, computes the full
//! transitive closure of dependents. This determines which files, tests,
//! and entry points need to be re-checked after a change.
//!
//! A barrel (a file with re-exports) exposes the names that its re-export
//! edges carry. For `SelectionTask::Typecheck` the computation tracks which of
//! those names changed and selects only importers that read one of them. Star
//! re-exports and namespace imports carry no name and collapse to
//! unconditional propagation. `SelectionTask::Test` does not track names.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};

use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, SymbolId};

use crate::reducer::builtins::barrel_classifier::BARREL;
use crate::reducer::builtins::rust::RUST_PATH_OVERRIDE;
use crate::reducer::builtins::rust_include_edges::{RUST_HIDDEN, RUST_REACHED};
use crate::types::{FileEdge, FileNode, ImportGraph};

/// The task that a selection is for. The task decides which edges the
/// affected-set computation follows.
///
/// `Typecheck` follows every edge. A type check reads the type-only imports,
/// so it is the default and gives the selection of the callers that pass no
/// task.
///
/// `Test` skips an edge that is explicitly type-only. A test runner erases
/// such an import, so the test never loads the imported module through it.
/// An edge is explicitly type-only when the source has the `type` keyword on
/// the whole statement (`import type`, `export type`, `export type * from`)
/// or on every specifier (`import { type A, type B } from "./x"`). A tsconfig
/// that keeps the inline form (`verbatimModuleSyntax`, `preserveValueImports`,
/// `importsNotUsedAsValues`, or a config that soll cannot read) makes the
/// compiler keep the import as a side effect. Its edge is `EdgeKind::SideEffect`
/// and `Test` treats it as reading every export. An import that is only used
/// as a type but has no `type` keyword stays a runtime edge for both tasks.
///
/// `Test` does not prune through a barrel. A test that loads a barrel loads
/// every module that the barrel re-exports, so every export of a reached
/// barrel counts as changed. `Typecheck` reads only the names that a file
/// uses, so it keeps the barrel filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionTask {
    Test,
    #[default]
    Typecheck,
}

impl std::str::FromStr for SelectionTask {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "test" => Ok(SelectionTask::Test),
            "typecheck" => Ok(SelectionTask::Typecheck),
            other => Err(format!(
                "unknown task `{other}`, expected `test` or `typecheck`"
            )),
        }
    }
}

impl SelectionTask {
    /// Returns whether the affected-set computation follows `edge` for this
    /// task.
    ///
    /// `Typecheck` follows every edge. `Test` follows an edge only when the
    /// compiler does not erase it, that is when `is_type_only` is not set.
    pub fn follows(self, edge: &FileEdge) -> bool {
        match self {
            SelectionTask::Typecheck => true,
            SelectionTask::Test => !edge.is_type_only,
        }
    }

    fn symbol_flow(self, edge: &FileEdge) -> Option<&SymbolFlow> {
        match self {
            SelectionTask::Test => None,
            SelectionTask::Typecheck => edge.symbol_flow.as_ref(),
        }
    }
}

/// Which exports of an affected file changed.
///
/// The value of a file only grows during the computation, so the worklist
/// reaches a fixpoint.
#[derive(Debug, Clone)]
enum Changed {
    /// Every export changed, or the file is not tracked by name.
    All,
    /// Only these exported names of a barrel changed.
    Names(HashSet<SymbolId>),
}

impl Changed {
    /// Merges `other` into `self` and returns `true` when `self` grew.
    fn merge(&mut self, other: Changed) -> bool {
        match (&mut *self, other) {
            (Changed::All, _) => false,
            (slot, Changed::All) => {
                *slot = Changed::All;
                true
            }
            (Changed::Names(have), Changed::Names(add)) => {
                let before = have.len();
                have.extend(add);
                have.len() > before
            }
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
    /// Derived from the keys of the worklist's reached map. Kept as a `HashSet` so that
    /// `all_files()` can return a `&HashSet<FileId>` reference and callers can
    /// use `.contains()`, `.len()`, and `.is_empty()` without collecting.
    files: HashSet<FileId>,
    task: SelectionTask,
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
        task: SelectionTask,
    ) -> Self {
        Self::compute_with_deps_overlaid(
            changed_files,
            changed_packages,
            &HashSet::new(),
            graph,
            task,
        )
    }

    /// Like [`compute_with_deps`](AffectedSet::compute_with_deps) for a graph
    /// that has the committed edges of the files in `dirty`.
    ///
    /// Every dirty file must be in `changed_files`. It changes every export,
    /// whatever the graph says about it, and the closure follows no symbol
    /// pruning through it: its barrel status and its re-export names come from
    /// HEAD and the working tree may differ. The outgoing edges of a dirty file
    /// do not matter, because the closure starts at the file. The result
    /// contains the result of a fresh build of the working tree, and differs
    /// from it only where that pruning applies.
    pub fn compute_with_deps_overlaid(
        changed_files: &[FileId],
        changed_packages: &HashSet<String>,
        dirty: &HashSet<FileId>,
        graph: &ImportGraph,
        task: SelectionTask,
    ) -> Self {
        // Resolve changed packages to source files.
        let mut seed_files: Vec<FileId> = changed_files.to_vec();
        for pkg_name in changed_packages {
            for &file_id in graph.files_importing_external(pkg_name) {
                seed_files.push(file_id);
            }
        }
        // Reuse the standard BFS from the combined seed set.
        Self::compute_inner(&seed_files, dirty, graph, task)
    }

    /// Computes the affected set from a set of changed file ids.
    ///
    /// Runs a worklist on the reverse (imported_by) index until no file's
    /// [`Changed`] value grows. A changed file, a non-barrel and a barrel that
    /// reached a wildcard edge change all of their exports. For
    /// [`SelectionTask::Typecheck`], a barrel that only reached named edges
    /// changes the names on those edges, and a file is processed again each
    /// time its value grows. An importer joins the set only when its edge reads
    /// a changed name or carries no name. For [`SelectionTask::Test`], every
    /// reached barrel passes [`Changed::All`] to its importers.
    ///
    /// The `task` decides which edges the worklist follows, see [`SelectionTask`].
    ///
    /// For [`SelectionTask::Typecheck`], symbol-level filtering through barrels
    /// assumes that a re-exported module has no top-level side effects.
    pub fn compute(changed: &[FileId], graph: &ImportGraph, task: SelectionTask) -> Self {
        Self::compute_inner(changed, &HashSet::new(), graph, task)
    }

    /// Computes the set of tests that a change affects.
    ///
    /// Uses [`SelectionTask::Test`], so a reached barrel passes every export to
    /// its importers. A caller that selects tests has no task to choose.
    pub fn compute_for_tests(changed: &[FileId], graph: &ImportGraph) -> Self {
        Self::compute(changed, graph, SelectionTask::Test)
    }

    fn compute_inner(
        changed: &[FileId],
        dirty: &HashSet<FileId>,
        graph: &ImportGraph,
        task: SelectionTask,
    ) -> Self {
        let mut reached: HashMap<FileId, Changed> = HashMap::new();
        let mut queue: VecDeque<FileId> = VecDeque::new();
        let mut queued: HashSet<FileId> = HashSet::new();

        for &file_id in changed {
            if reached.insert(file_id, Changed::All).is_none() {
                queue.push_back(file_id);
                queued.insert(file_id);
            }
        }

        while let Some(current) = queue.pop_front() {
            queued.remove(&current);
            let Some(current_changed) = reached.get(&current).cloned() else {
                continue;
            };
            let current_is_barrel = dirty.contains(&current) || Self::is_barrel(graph, current);
            for edge in graph.imported_by(current).filter(|e| task.follows(e)) {
                let importer = edge.from;
                let importer_is_barrel = Self::is_barrel(graph, importer);
                let Some(contribution) = Self::contribution(
                    &current_changed,
                    current_is_barrel,
                    task.symbol_flow(edge),
                    importer_is_barrel,
                ) else {
                    continue;
                };
                let grew = match reached.entry(importer) {
                    Entry::Occupied(mut slot) => slot.get_mut().merge(contribution),
                    Entry::Vacant(slot) => {
                        slot.insert(contribution);
                        true
                    }
                };
                if grew && queued.insert(importer) {
                    queue.push_back(importer);
                }
            }
        }

        let files: HashSet<FileId> = reached.into_keys().collect();

        Self { files, task }
    }

    fn is_barrel(graph: &ImportGraph, file_id: FileId) -> bool {
        graph
            .node(file_id)
            .is_some_and(|n| n.annotations.has(&BARREL))
    }

    /// Returns what a changed file passes to the importer on `edge`, or `None`
    /// when the importer does not read a changed name.
    ///
    /// A barrel that changed every export passes that to all of its importers.
    /// A changed name on an edge to a barrel importer becomes the names on that
    /// edge, because a re-export lists the names it exposes. Any other
    /// importer changes all of its exports.
    fn contribution(
        current: &Changed,
        current_is_barrel: bool,
        flow: Option<&SymbolFlow>,
        importer_is_barrel: bool,
    ) -> Option<Changed> {
        let names: &[SymbolId] = flow.map_or(&[], |f| f.names.as_slice());
        let reads_every_export = flow.is_none_or(|f| f.is_wildcard || f.names.is_empty());
        let exposed = || {
            if importer_is_barrel && !names.is_empty() {
                Changed::Names(names.iter().copied().collect())
            } else {
                Changed::All
            }
        };
        match current {
            Changed::All if current_is_barrel => Some(Changed::All),
            Changed::All => Some(exposed()),
            Changed::Names(changed) => {
                let reads_changed_name = if reads_every_export {
                    !changed.is_empty()
                } else {
                    names.iter().any(|name| changed.contains(name))
                };
                reads_changed_name.then(exposed)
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
    /// The closure uses the [`SelectionTask`] that computed this set.
    ///
    /// For Workspace scope, seeding all nodes and running BFS yields all files
    /// (same result as verbatim union), so behavior there is unchanged.
    ///
    /// Centralizes deopt-scope resolution so every caller (CLI, napi) applies
    /// deopts identically.
    pub fn apply_deopts(&mut self, graph: &ImportGraph, deopts: &[soll_lockfile::manifest::Deopt]) {
        self.apply_deopts_with_packages(graph, deopts, &|_| false, SelectionTask::default());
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
    ///
    /// For `SelectionTask::Test` a deopt of a Bazel file selects nothing,
    /// because a test run never reads Bazel files. This is the one place
    /// that applies the rule, so the CLI, napi and jni agree. `apply_deopts`
    /// uses the default task and keeps every deopt.
    ///
    /// Returns the deopts that this call applied, so a caller reports the
    /// same deopts that shaped the selection.
    pub fn apply_deopts_with_packages<'a>(
        &mut self,
        graph: &ImportGraph,
        deopts: &'a [soll_lockfile::manifest::Deopt],
        is_package_root: &dyn Fn(&str) -> bool,
        task: SelectionTask,
    ) -> Vec<std::borrow::Cow<'a, soll_lockfile::manifest::Deopt>> {
        let mut package_root_cache: HashMap<String, bool> = HashMap::new();
        let mut applied = Vec::new();
        let mut decoded: HashMap<FileId, Decoded> = HashMap::new();
        let mut all_seeds: Vec<FileId> = Vec::new();
        let sorted = std::cell::OnceCell::new();
        let sorted = || sorted.get_or_init(|| SortedNodes::new(graph));
        for deopt in deopts {
            if task == SelectionTask::Test && deopt.kind.is_bazel() {
                continue;
            }
            let mut shown = std::borrow::Cow::Borrowed(deopt);
            let seeds: Vec<FileId> = match &deopt.scope {
                soll_lockfile::manifest::DeoptScope::BazelPackage(dir) => graph
                    .nodes_by_path()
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
                    sorted().nodes.iter().map(|n| n.file_id).collect()
                }
                soll_lockfile::manifest::DeoptScope::RootPackage(except) => {
                    let prefixes: Vec<String> =
                        except.iter().map(|prefix| format!("{prefix}/")).collect();
                    sorted()
                        .nodes
                        .iter()
                        .filter(|n| {
                            !prefixes
                                .iter()
                                .any(|prefix| n.path.as_str().starts_with(prefix.as_str()))
                        })
                        .map(|n| n.file_id)
                        .collect()
                }
                soll_lockfile::manifest::DeoptScope::CargoPackage(package) => {
                    match cargo_package_seeds(graph, sorted(), package, &mut decoded) {
                        Seeds::Files(files) => files,
                        Seeds::All(why) => {
                            shown = std::borrow::Cow::Owned(soll_lockfile::manifest::Deopt {
                                reason: format!(
                                    "{}; package {} has {why}, so the selection of main applies",
                                    deopt.reason, package.prefix
                                ),
                                scope: soll_lockfile::manifest::DeoptScope::Workspace,
                                ..deopt.clone()
                            });
                            sorted().nodes.iter().map(|n| n.file_id).collect()
                        }
                    }
                }
                soll_lockfile::manifest::DeoptScope::Package(prefix) => sorted()
                    .under(&format!("{prefix}/"))
                    .iter()
                    .map(|n| n.file_id)
                    .collect(),
            };
            applied.push(shown);
            all_seeds.extend(seeds);
        }
        let closure = Self::compute(&all_seeds, graph, self.task);
        self.union_extend(closure.all_files().iter().copied());
        applied
    }
}

/// The graph nodes in path order, sorted once for all deopts of a call.
///
/// The nodes below a folder are one run of this list, so a lookup needs no scan of the graph.
struct SortedNodes<'g> {
    nodes: Vec<&'g FileNode>,
    hidden: Vec<&'g FileNode>,
}

impl<'g> SortedNodes<'g> {
    fn new(graph: &'g ImportGraph) -> Self {
        let nodes: Vec<&FileNode> = graph.nodes_by_path().collect();
        let hidden = nodes
            .iter()
            .copied()
            .filter(|node| node.annotations.has(&RUST_HIDDEN))
            .collect();
        Self { nodes, hidden }
    }

    /// The nodes whose path starts with `prefix`, in path order.
    fn under(&self, prefix: &str) -> &[&'g FileNode] {
        let start = self
            .nodes
            .partition_point(|node| node.path.as_str() < prefix);
        let rest = &self.nodes[start..];
        &rest[..rest.partition_point(|node| node.path.as_str().starts_with(prefix))]
    }

    fn at(&self, path: &str) -> Option<&'g FileNode> {
        self.nodes
            .binary_search_by(|node| node.path.as_str().cmp(path))
            .ok()
            .map(|at| self.nodes[at])
    }
}

/// The seeds of a Cargo package, or the reason that the package keeps the selection of `main`.
enum Seeds {
    Files(Vec<FileId>),
    All(&'static str),
}

/// What the annotations of a file say about the paths that it names. Decoded once for each request.
#[derive(Default)]
struct Decoded {
    hidden: bool,
    reached: HashSet<String>,
    written: Vec<String>,
    tails: HashSet<String>,
}

impl Decoded {
    fn of(node: &FileNode) -> Self {
        let mut decoded = Self {
            hidden: node.annotations.has(&RUST_HIDDEN),
            ..Self::default()
        };
        if node.annotations.has(&RUST_REACHED) {
            let reached: Option<HashMap<String, String>> = node.annotations.get(&RUST_REACHED);
            decoded.reached = reached.into_iter().flat_map(HashMap::into_keys).collect();
        }
        if node.annotations.has(&RUST_PATH_OVERRIDE) {
            let overrides: Option<HashMap<String, Vec<String>>> =
                node.annotations.get(&RUST_PATH_OVERRIDE);
            decoded.written = overrides
                .into_iter()
                .flat_map(HashMap::into_values)
                .flatten()
                .collect();
            for written in &decoded.written {
                let mut tail = written.as_str();
                while let Some(rest) = tail.strip_prefix("../").or_else(|| tail.strip_prefix("./"))
                {
                    tail = rest;
                }
                if !tail.is_empty() {
                    decoded.tails.insert(tail.to_owned());
                }
            }
        }
        decoded
    }

    /// Whether the file names `path` with a `#[path]` attribute or an include.
    ///
    /// A file that a path names belongs to the crate that names it, whatever folder it is in.
    fn names(&self, path: &str) -> bool {
        self.reached.contains(path)
            || self.tails.contains(path)
            || path
                .match_indices('/')
                .any(|(at, _)| self.tails.contains(&path[at + 1..]))
    }
}

/// The root-relative path that `written` names from `directory`, or `None` when it leaves the root.
fn resolve_written(directory: &str, written: &str) -> Option<String> {
    let mut parts: Vec<&str> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in written.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// Selects the files of a Cargo package.
///
/// Only a closed list of forms is followed: the files below the folder, the Cargo target roots,
/// `mod` and `#[path]` edges of the graph and literal includes. A `path =` in a macro, an include
/// that names every file and a path that crosses a symbolic link are outside the list. Then the
/// package keeps the selection of `main` (every file) and says why.
fn cargo_package_seeds(
    graph: &ImportGraph,
    sorted: &SortedNodes,
    package: &soll_lockfile::manifest::CargoPackageScope,
    decoded: &mut HashMap<FileId, Decoded>,
) -> Seeds {
    let prefix = format!("{}/", package.prefix);
    let owner_length = |links: &soll_lockfile::manifest::CargoPackageLinks, path: &str| {
        links
            .packages
            .iter()
            .filter(|dir| {
                path.strip_prefix(dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            })
            .map(|dir| dir.len())
            .max()
    };
    let mut seen: HashSet<FileId> = HashSet::new();
    let mut seeds: Vec<FileId> = Vec::new();
    let mut hidden_outside: HashSet<FileId> = HashSet::new();
    let mut inside: Vec<&FileNode> = sorted.under(&prefix).to_vec();
    if !package.roots.is_empty() {
        inside.extend(package.roots.iter().filter_map(|root| sorted.at(root)));
        inside.sort_unstable_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
        inside.dedup_by_key(|node| node.file_id);
    }
    for node in inside {
        seen.insert(node.file_id);
        seeds.push(node.file_id);
    }
    for node in &sorted.hidden {
        if !seen.contains(&node.file_id) {
            hidden_outside.insert(node.file_id);
        }
    }
    if package.may_have_path_dependencies {
        if let Some(why) = package.links.get().unsafe_root {
            return Seeds::All(why);
        }
    }
    if !hidden_outside.is_empty() && dependency_reaches(graph, sorted, package, &hidden_outside) {
        return Seeds::All(HIDDEN_PATH);
    }
    let node_count = graph.node_count();
    let mut expanded: HashSet<String> = HashSet::new();
    let mut reached: HashSet<FileId> = HashSet::new();
    let mut next = 0;
    while next < seeds.len() {
        let from = seeds[next];
        next += 1;
        let Some(from_node) = graph.node(from) else {
            continue;
        };
        let from_path = from_node.path.as_str();
        if package.link_check.crosses(from_path) {
            return Seeds::All(SYMBOLIC_LINK);
        }
        if !from_path.ends_with(".rs") {
            continue;
        }
        let named = decoded
            .entry(from)
            .or_insert_with(|| Decoded::of(from_node));
        if named.hidden {
            return Seeds::All(HIDDEN_PATH);
        }
        let directory = from_path.rsplit_once('/').map_or("", |(dir, _)| dir);
        for written in &named.written {
            match resolve_written(directory, written) {
                Some(resolved) if !package.link_check.crosses(&resolved) => {}
                Some(_) => return Seeds::All(SYMBOLIC_LINK),
                None => return Seeds::All(LEAVING_PATH),
            }
        }
        if !from_path.starts_with(&prefix) && expanded.insert(directory.to_string()) {
            let links = package.links.get();
            let owner = owner_length(links, from_path);
            let directory_prefix = if directory.is_empty() {
                String::new()
            } else {
                format!("{directory}/")
            };
            for node in sorted.under(&directory_prefix) {
                if owner_length(links, node.path.as_str()) == owner && seen.insert(node.file_id) {
                    seeds.push(node.file_id);
                }
            }
        }
        let edges: Vec<&FileEdge> = graph.imports(from).collect();
        if edges.len() + 1 >= node_count {
            return Seeds::All(UNRESOLVED_INCLUDE);
        }
        let from_reached = reached.contains(&from);
        for edge in edges {
            let Some(target) = graph.node(edge.to) else {
                continue;
            };
            let path = target.path.as_str();
            let inside = path.starts_with(&prefix);
            let named = !inside && (from_reached || named.names(path));
            if !inside && !named && is_crate_use(package, path) {
                continue;
            }
            if path.ends_with(".rs") && seen.insert(edge.to) {
                seeds.push(edge.to);
                if named {
                    reached.insert(edge.to);
                }
            }
        }
    }
    Seeds::Files(seeds)
}

const HIDDEN_PATH: &str = "a `path =` that the module walk cannot follow";
const LEAVING_PATH: &str = "a `#[path]` that leaves the repository from the folder of its file";
const SYMBOLIC_LINK: &str = "a path that crosses a symbolic link";
const UNRESOLVED_INCLUDE: &str = "an include that names every file";

/// Whether the files of the dependencies of the package, or the files that they reach, have a
/// hidden path. The walk starts at each file in a dependency folder and at each dependency root.
fn dependency_reaches(
    graph: &ImportGraph,
    sorted: &SortedNodes,
    package: &soll_lockfile::manifest::CargoPackageScope,
    hidden: &HashSet<FileId>,
) -> bool {
    let roots = &package.links.get().roots;
    let mut visited: HashSet<FileId> = HashSet::new();
    let links = package.links.get();
    let mut stack: Vec<FileId> = if links.dependencies.iter().any(|dir| dir.is_empty()) {
        sorted
            .nodes
            .iter()
            .filter(|node| {
                is_crate_use(package, node.path.as_str())
                    || roots.iter().any(|root| root == node.path.as_str())
            })
            .map(|node| node.file_id)
            .collect()
    } else {
        let mut starts: Vec<FileId> = links
            .dependencies
            .iter()
            .flat_map(|dir| sorted.under(&format!("{dir}/")))
            .map(|node| node.file_id)
            .chain(
                roots
                    .iter()
                    .filter_map(|root| sorted.at(root))
                    .map(|node| node.file_id),
            )
            .collect();
        let mut listed: HashSet<FileId> = HashSet::new();
        starts.retain(|file| listed.insert(*file));
        starts
    };
    visited.extend(stack.iter().copied());
    let node_count = graph.node_count();
    while let Some(from) = stack.pop() {
        if hidden.contains(&from) {
            return true;
        }
        let edges: Vec<&FileEdge> = graph.imports(from).collect();
        if edges.len() + 1 >= node_count {
            return true;
        }
        for edge in edges {
            if visited.insert(edge.to) {
                stack.push(edge.to);
            }
        }
    }
    false
}

fn is_crate_use(package: &soll_lockfile::manifest::CargoPackageScope, path: &str) -> bool {
    let links = package.links.get();
    let owned_by_dependency = links.dependencies.iter().any(|dir| {
        !dir.is_empty()
            && path
                .strip_prefix(dir.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    });
    let root_dependency = links.dependencies.iter().any(|dir| dir.is_empty());
    owned_by_dependency
        || (root_dependency
            && !links.packages.iter().any(|dir| {
                path.strip_prefix(dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            }))
}
