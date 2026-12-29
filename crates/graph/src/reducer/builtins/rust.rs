//! SpecifierReducer for Rust module resolution.
//!
//! Rust imports use a variety of path kinds (`mod foo;`, `use crate::…`,
//! `use super::…`, `use self::…`, `use some_crate::…`) rather than a single
//! uniform syntax. This reducer intercepts specifiers from `.rs` source files
//! and maps them to concrete source files using [`RustResolver`].
//!
//! The reducer is language-scoped: it only handles imports originating from
//! `.rs` files, returning [`SpecifierResolution::Skip`] for all other files.
//!
//! On first use the reducer builds a [`CrateMap`] from the workspace topology
//! and caches it for the lifetime of the pipeline run via [`OnceLock`], so
//! the O(n) build cost is paid only once across all specifier resolutions.
//!
//! The import kind (e.g. `"ModDeclaration"`, `"CrateRelative"`) and optional
//! `#[path]` override are read from the `"rust.kind"` and `"rust.path_override"`
//! annotations on the originating file's [`FileFact`] in `ctx.facts`. These
//! annotations are written by [`soll_parser::RustParser`] during fact
//! extraction.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{AnnotationKey, FileId, TypeTag, WorkspaceTopology};
use soll_discovery::cargo::cargo_member_packages;
use soll_discovery::cargo::{build_cargo_crate_map, cargo_package_metadata, CargoCrateMap};
use soll_discovery::cargo_legacy::{legacy_cargo_crate_map, legacy_cargo_packages};
use soll_parser::rust::{GLOB_SPECIFIER_SUFFIX, NESTED_MOD_SPECIFIER_PREFIX};
use soll_resolver::cargo_targets::{
    cargo_targets, package_dir_of, package_name, CargoTarget, TargetKind,
};
use soll_resolver::rust::{DepScope, LibEntries, RustImportKind, RustResolver};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// Typed annotation key for Rust import kind annotations.
///
/// Defined locally because the parser crate's `RUST_KIND` constant is private.
/// The key name and tag must match the parser's definition exactly.
pub(crate) const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

const RUST_KIND_ALSO: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.kind_also", TypeTag::HashMapStringVecString);

/// Typed annotation key for Rust `#[path = "..."]` overrides.
///
/// Defined locally because the parser crate's `RUST_PATH_OVERRIDE` constant is
/// private. The key name and tag must match the parser's definition exactly.
pub(crate) const RUST_PATH_OVERRIDE: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.path_override", TypeTag::HashMapStringVecString);

// ── CrateMap ─────────────────────────────────────────────────────────────────

/// Metadata for a single Rust crate used by [`RustReducer`] during resolution.
///
/// Populated once from the workspace topology and the Cargo dependency graph.
/// Entries are keyed by a directory prefix string (root-relative) that is used
/// to find the owning crate for any given source file.
#[derive(Debug)]
pub(super) struct CrateInfo {
    /// Absolute path to the crate's directory.
    pub(super) crate_dir: PathBuf,

    /// `true` for a package that is not a workspace member.
    ///
    /// Such a package resolves only against its own path dependencies.
    standalone: bool,

    own_name: Option<String>,

    /// Absolute path to the crate's entry file (`src/lib.rs` or `src/main.rs`).
    ///
    /// Passed to [`RustResolver`] so it can identify the crate root (which has
    /// `src/` as its module directory rather than a sibling directory).
    pub(super) crate_root: PathBuf,

    /// Absolute path to the crate's source directory (e.g. `/repo/src`).
    ///
    /// Passed to [`RustResolver`] as the starting point for `crate::…` paths.
    pub(super) crate_src_dir: PathBuf,

    /// Absolute paths of all Cargo target roots of the package.
    ///
    /// Passed to [`RustResolver`] so that `mod` declarations in test, bench,
    /// example and extra binary targets resolve from the target's directory.
    pub(super) target_roots: Vec<PathBuf>,

    pub(super) harness_roots: Vec<PathBuf>,

    /// Path-based production dependencies, keyed by normalised crate name.
    ///
    /// Maps crate name (underscored) → absolute path to the dependency's root
    /// directory. Only path-based deps are included; registry and git deps are
    /// excluded because they have no on-disk source to trace.
    pub(super) prod_deps: HashMap<String, PathBuf>,

    /// Path-based dev dependencies, keyed by normalised crate name.
    ///
    /// Same shape as `prod_deps` but sourced from `[dev-dependencies]`.
    pub(super) dev_deps: HashMap<String, PathBuf>,
}

/// Crate map used by [`RustReducer`] to locate the owning crate for any `.rs`
/// file and to build the `workspace_crates` map for the [`RustResolver`].
///
/// Entries are sorted by prefix length (longest first) so that the first match
/// in a linear scan is always the most specific owning crate, even in workspaces
/// with nested crate directories.
#[derive(Debug)]
pub(super) struct CrateMap {
    /// Each entry: (`<root-relative-prefix>/`, `CrateInfo`).
    ///
    /// Prefix strings end with `/` so that `starts_with` tests do not
    /// accidentally match a sibling path whose prefix is a proper extension of
    /// another crate's prefix (e.g. `crates/foo` vs `crates/foo-extra`).
    entries: Vec<(String, Arc<CrateInfo>)>,
}

impl CrateMap {
    /// Builds a crate map from the workspace topology and Cargo dependency data.
    ///
    /// For each `WorkspacePackage` in `topology`:
    /// 1. Determines the absolute crate directory from `root` and `pkg.path`.
    /// 2. Derives the entry file from `pkg.source_entry` or `pkg.main_entry`.
    /// 3. Reads per-crate dependency information from `cargo_map`.
    /// 4. Inserts an entry keyed by the root-relative prefix of the crate dir.
    ///
    /// The resulting entries are sorted by descending prefix length so that
    /// `find_owning_crate` always matches the most specific crate first.
    pub(super) fn build(
        root: &Path,
        topology: &WorkspaceTopology,
        cargo_map: &CargoCrateMap,
        vfs: &dyn soll_core::Vfs,
        main_rule: bool,
    ) -> Self {
        let mut entries: Vec<(String, Arc<CrateInfo>)> = Vec::new();

        for pkg in topology.packages() {
            // Resolve the crate directory as an absolute path.
            let crate_dir = if pkg.path.as_os_str().is_empty() || pkg.path == Path::new(".") {
                root.to_path_buf()
            } else if main_rule {
                root.join(&pkg.path)
            } else {
                normalize_path(&root.join(&pkg.path))
            };

            // Determine the entry file: source_entry (lib.rs) preferred over main_entry.
            let entry_rel = pkg
                .source_entry
                .as_deref()
                .or(pkg.main_entry.as_deref())
                .unwrap_or("src/lib.rs");
            let crate_root = crate_dir.join(entry_rel);
            let crate_src_dir = crate_root.parent().unwrap_or(&crate_dir).to_path_buf();
            let targets = cargo_targets(&crate_dir, vfs);
            let harness_roots = harness_roots_of(&targets);
            let target_roots = targets.into_iter().map(|t| t.root).collect();

            // Look up per-crate dependency metadata (hyphen-normalised crate name).
            let normalised_name = pkg.name.replace('-', "_");
            let (prod_deps, dev_deps) = if let Some(meta) = cargo_map.get(&normalised_name) {
                (meta.prod_deps.clone(), meta.dev_deps.clone())
            } else {
                (HashMap::new(), HashMap::new())
            };

            // Build the root-relative prefix used to match source files.
            // Use `RootRelativePath::from_absolute` to get a forward-slash string,
            // then append `/` to avoid partial-name clashes.
            let prefix = match RootRelativePath::from_absolute(&crate_dir, root) {
                Some(rel) if main_rule || !rel.as_str().is_empty() => format!("{}/", rel.as_str()),
                _ => String::new(),
            };

            entries.push((
                prefix,
                Arc::new(CrateInfo {
                    crate_dir,
                    standalone: false,
                    own_name: None,
                    crate_root,
                    crate_src_dir,
                    target_roots,
                    harness_roots,
                    prod_deps,
                    dev_deps,
                }),
            ));
        }

        // Sort descending by prefix length so the longest (most specific) prefix
        // is tried first during `find_owning_crate`.
        entries.sort_by_key(|e| std::cmp::Reverse(e.0.len()));

        Self { entries }
    }

    /// Returns the [`CrateInfo`] for the crate that owns `root_relative_path`.
    ///
    /// Uses a linear longest-prefix match over `entries`. Returns `None` when
    /// no crate directory is a prefix of the given path (e.g. orphaned files
    /// outside any registered crate).
    pub(super) fn find_owning_crate(&self, root_relative_path: &str) -> Option<&Arc<CrateInfo>> {
        for (prefix, info) in &self.entries {
            if prefix.is_empty() || root_relative_path.starts_with(prefix.as_str()) {
                return Some(info);
            }
        }
        None
    }
}

fn harness_roots_of(targets: &[CargoTarget]) -> Vec<PathBuf> {
    targets
        .iter()
        .filter(|target| {
            matches!(
                target.kind,
                TargetKind::Test | TargetKind::Bench | TargetKind::Example
            )
        })
        .map(|target| target.root.clone())
        .collect()
}

pub(super) fn standalone_crate_info(
    crate_dir: &Path,
    root: &Path,
    vfs: &dyn soll_core::Vfs,
) -> Option<CrateInfo> {
    let meta = cargo_package_metadata(crate_dir, root, vfs)?;
    let targets = cargo_targets(crate_dir, vfs);
    let crate_root = [TargetKind::Lib, TargetKind::Bin]
        .iter()
        .find_map(|kind| targets.iter().find(|t| t.kind == *kind))
        .map_or_else(|| crate_dir.join("src/lib.rs"), |t| t.root.clone());
    let crate_src_dir = crate_root.parent().unwrap_or(crate_dir).to_path_buf();
    Some(CrateInfo {
        crate_dir: crate_dir.to_path_buf(),
        standalone: true,
        own_name: package_name(crate_dir, vfs).map(|name| name.replace('-', "_")),
        crate_root,
        crate_src_dir,
        harness_roots: harness_roots_of(&targets),
        target_roots: targets.into_iter().map(|t| t.root).collect(),
        prod_deps: meta.prod_deps,
        dev_deps: meta.dev_deps,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LookupMode {
    MainOnly,
    Additive,
}

impl LookupMode {
    fn from_env() -> Self {
        match std::env::var("SOLL_RUST_LOOKUP").as_deref() {
            Ok("main") if cfg!(debug_assertions) => Self::MainOnly,
            _ => Self::Additive,
        }
    }
}

#[derive(Debug)]
struct MainLookup {
    crate_map: CrateMap,
    topology_crates: Vec<(String, PathBuf)>,
}

impl MainLookup {
    fn build(root: &Path, topology: &WorkspaceTopology, vfs: &dyn soll_core::Vfs) -> Self {
        let cargo_map = legacy_cargo_crate_map(root, vfs);
        Self {
            crate_map: CrateMap::build(root, topology, &cargo_map, vfs, true),
            topology_crates: topology_crates(root, topology),
        }
    }
}

pub(super) fn topology_with_member_packages(
    root: &Path,
    topology: &WorkspaceTopology,
    vfs: &dyn soll_core::Vfs,
) -> WorkspaceTopology {
    let main_cargo = legacy_cargo_packages(root, vfs);
    let others = topology
        .packages()
        .iter()
        .filter(|pkg| !main_cargo.contains(pkg))
        .cloned()
        .collect();
    let mut merged = WorkspaceTopology::new(root.to_path_buf(), others);
    merged.merge(WorkspaceTopology::new(
        root.to_path_buf(),
        cargo_member_packages(root, vfs),
    ));
    merged
}

fn topology_crates(root: &Path, topology: &WorkspaceTopology) -> Vec<(String, PathBuf)> {
    topology
        .packages()
        .iter()
        .map(|pkg| {
            let pkg_dir = if pkg.path.as_os_str().is_empty() || pkg.path == Path::new(".") {
                root.to_path_buf()
            } else {
                root.join(&pkg.path)
            };
            (pkg.name.replace('-', "_"), pkg_dir)
        })
        .collect()
}

pub(super) fn workspace_crates_of(
    topology: &WorkspaceTopology,
    root: &Path,
    crate_info: &CrateInfo,
) -> HashMap<String, PathBuf> {
    let mut workspace_crates: HashMap<String, PathBuf> = HashMap::new();
    for pkg in topology
        .packages()
        .iter()
        .filter(|_| !crate_info.standalone)
    {
        let pkg_dir = if pkg.path.as_os_str().is_empty() || pkg.path == Path::new(".") {
            root.to_path_buf()
        } else {
            root.join(&pkg.path)
        };
        workspace_crates.insert(pkg.name.replace('-', "_"), pkg_dir);
    }
    for (name, path) in crate_info.prod_deps.iter().chain(&crate_info.dev_deps) {
        workspace_crates
            .entry(name.clone())
            .or_insert_with(|| path.clone());
    }
    workspace_crates
}

// ── RustReducer ──────────────────────────────────────────────────────────────

/// SpecifierReducer that resolves Rust module path specifiers.
///
/// Handles specifiers originating from `.rs` source files by reading the
/// `"rust.kind"` annotation from the originating file's fact and delegating to
/// [`RustResolver`]. Non-Rust files receive [`SpecifierResolution::Skip`] so
/// the next reducer in the pipeline has a chance to handle them.
///
/// The [`CrateMap`] is built lazily on the first `.rs` specifier and cached for
/// the entire pipeline run via [`OnceLock`], amortising the O(n) build cost.
#[derive(Debug)]
pub struct RustReducer {
    /// Lazily-built crate map, populated on the first `.rs` specifier.
    ///
    /// `OnceLock` is used because `SpecifierReducer::resolve_specifier` takes
    /// `&self` (not `&mut self`). The lock ensures the map is built exactly once.
    crate_map: OnceLock<CrateMap>,

    main_lookup: OnceLock<MainLookup>,

    path_loaded_files: OnceLock<Arc<HashSet<PathBuf>>>,

    member_topology: OnceLock<WorkspaceTopology>,

    mode: LookupMode,

    /// Nearest package directory per source directory.
    package_dirs: Mutex<HashMap<PathBuf, Option<PathBuf>>>,

    candidates: Mutex<HashMap<(CandidateSet, usize), Vec<Candidate>>>,

    /// Crate info per package directory that is not a workspace member.
    standalone_crates: Mutex<HashMap<PathBuf, Option<Arc<CrateInfo>>>>,

    lib_entries: LibEntries,
}

impl RustReducer {
    /// Creates a new instance with an empty (not yet built) crate map cache.
    pub fn new() -> Self {
        Self {
            crate_map: OnceLock::new(),
            main_lookup: OnceLock::new(),
            path_loaded_files: OnceLock::new(),
            member_topology: OnceLock::new(),
            mode: LookupMode::from_env(),
            package_dirs: Mutex::new(HashMap::new()),
            candidates: Mutex::new(HashMap::new()),
            standalone_crates: Mutex::new(HashMap::new()),
            lib_entries: LibEntries::enabled(),
        }
    }

    fn owning_crate(
        &self,
        crate_map: &CrateMap,
        from_rel: &RootRelativePath,
        from_abs: &Path,
        ctx: &ReducerContext<'_>,
    ) -> Option<Arc<CrateInfo>> {
        let member = crate_map.find_owning_crate(from_rel.as_str());
        let package_dir = self.nearest_package_dir(from_abs, ctx.root, ctx.vfs);
        match (member, package_dir) {
            (Some(member), Some(dir))
                if dir != member.crate_dir && dir.starts_with(&member.crate_dir) =>
            {
                self.standalone_crate(&dir, ctx)
            }
            (None, Some(dir)) => self.standalone_crate(&dir, ctx),
            (member, _) => member.map(Arc::clone),
        }
    }

    fn standalone_crate(&self, dir: &Path, ctx: &ReducerContext<'_>) -> Option<Arc<CrateInfo>> {
        self.standalone_crates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(dir.to_path_buf())
            .or_insert_with(|| standalone_crate_info(dir, ctx.root, ctx.vfs).map(Arc::new))
            .clone()
    }

    fn nearest_package_dir(
        &self,
        file: &Path,
        root: &Path,
        vfs: &dyn soll_core::Vfs,
    ) -> Option<PathBuf> {
        let parent = file.parent()?.to_path_buf();
        self.package_dirs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(parent)
            .or_insert_with(|| package_dir_of(file, root, vfs).map(|dir| normalize_path(&dir)))
            .clone()
    }
}

impl Default for RustReducer {
    /// Creates a default instance, equivalent to [`RustReducer::new`].
    fn default() -> Self {
        Self::new()
    }
}

fn is_rust_source(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e == "rs")
}

impl SpecifierReducer for RustReducer {
    fn name(&self) -> &str {
        "Rust"
    }

    fn resolves_per_importing_file(&self, from_file: &Path) -> bool {
        is_rust_source(from_file)
    }

    /// Resolve a Rust module specifier to a workspace file or external crate.
    ///
    /// Only processes imports originating from `.rs` files; all other files
    /// receive [`SpecifierResolution::Skip`] so the next reducer handles them.
    ///
    /// Resolution steps:
    /// 1. Gate on `.rs` extension — return `Skip` for any other file.
    /// 2. Get or build the [`CrateMap`] (cached after first call).
    /// 3. Convert `from_file` to a root-relative path to find the owning crate.
    /// 4. Find the owning crate — return `Unresolved` if none found.
    /// 5. Look up the `"rust.kind"` annotation for this specifier.
    /// 6. Parse the kind string into [`RustImportKind`] — return `Unresolved` if
    ///    the kind is absent or unrecognised.
    /// 7. Strip the `::*` suffix of a glob use to get the module path, and look
    ///    up the optional `"rust.path_override"` annotation for that path. It has
    ///    one entry for each `mod` declaration of the name. The first declaration
    ///    that resolves gives the resolution, and [`Self::extra_resolutions`] adds the others.
    /// 8. Build [`RustResolver`] with the owning crate's info and workspace deps.
    /// 9. Call `resolve_with_kind` and map the result.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let request = match self.request(specifier, from_file, ctx) {
            Ok(request) => request,
            Err(resolution) => return resolution,
        };
        self.resolve_request(&request, ctx)
    }

    fn added_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let Ok(mut request) = self.request(specifier, from_file, ctx) else {
            return Vec::new();
        };
        request.with_lib_entries = true;
        let mut found = Vec::new();
        if let SpecifierResolution::Resolved { file_id } = self.resolve_request(&request, ctx) {
            found.push(file_id);
        }
        for file_id in self.all_extras(specifier, &request, ctx) {
            if !found.contains(&file_id) {
                found.push(file_id);
            }
        }
        found
    }

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let Ok(request) = self.request(specifier, from_file, ctx) else {
            return Vec::new();
        };
        self.all_extras(specifier, &request, ctx)
    }
}

impl RustReducer {
    fn all_extras(
        &self,
        specifier: &str,
        request: &Request,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let mut found = self.extras_of_request(request, ctx);
        for kind in self.also_kinds(specifier, request, ctx) {
            let variant = Request {
                kind,
                ..request.clone()
            };
            let resolution = self.resolve_request(&variant, ctx);
            let own = match resolution {
                SpecifierResolution::Resolved { file_id } => Some(file_id),
                _ => None,
            };
            for file_id in own.into_iter().chain(self.extras_of_request(&variant, ctx)) {
                if !found.contains(&file_id) {
                    found.push(file_id);
                }
            }
        }
        found
    }

    fn lib_entries_of(&self, request: &Request) -> LibEntries {
        if request.with_lib_entries {
            self.lib_entries.clone()
        } else {
            LibEntries::default()
        }
    }

    fn resolve_request(
        &self,
        request: &Request,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let Some(candidate) = self.main_candidate(request, ctx) else {
            return SpecifierResolution::Unresolved;
        };
        for folder in self.module_folders(request, ctx) {
            for path_override in &request.path_overrides {
                let resolution = self.resolve_candidate(
                    request,
                    path_override.as_deref(),
                    &candidate,
                    folder,
                    ctx,
                );
                if resolution != SpecifierResolution::Unresolved {
                    return resolution;
                }
            }
        }
        SpecifierResolution::Unresolved
    }

    fn also_kinds(
        &self,
        specifier: &str,
        request: &Request,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<RustImportKind> {
        let from_file_id = FileId::from_root_relative(&request.from_rel, ctx.interner);
        let Some(fact) = ctx.facts.get(from_file_id) else {
            return Vec::new();
        };
        let also: Option<HashMap<String, Vec<String>>> = fact.annotations.get(&RUST_KIND_ALSO);
        also.as_ref()
            .and_then(|map| map.get(specifier))
            .into_iter()
            .flatten()
            .filter_map(|name| match name.as_str() {
                "CrateRelative" => Some(RustImportKind::CrateRelative),
                "SuperRelative" => Some(RustImportKind::SuperRelative),
                "SelfRelative" => Some(RustImportKind::SelfRelative),
                "ExternCrate" => Some(RustImportKind::ExternCrate),
                _ => None,
            })
            .filter(|kind| *kind != request.kind)
            .collect()
    }

    fn extras_of_request(&self, request: &Request, ctx: &mut ReducerContext<'_>) -> Vec<FileId> {
        let mut candidates = Vec::new();
        let folders = self.module_folders(request, ctx);
        if request.path_overrides.len() > 1 || folders.len() > 1 {
            candidates.extend(self.main_candidate(request, ctx));
        }
        if self.mode == LookupMode::Additive {
            candidates.extend(self.new_candidates(request, ctx));
            candidates.extend(self.main_candidate_with_dependencies_first(request, ctx));
        }
        let mut found: Vec<FileId> = Vec::new();
        for candidate in &candidates {
            for &folder in &folders {
                for path_override in &request.path_overrides {
                    if let SpecifierResolution::Resolved { file_id } = self.resolve_candidate(
                        request,
                        path_override.as_deref(),
                        candidate,
                        folder,
                        ctx,
                    ) {
                        if !found.contains(&file_id) {
                            found.push(file_id);
                        }
                    }
                }
            }
        }
        if request.kind == RustImportKind::SuperRelative {
            let main = self.main_candidate(request, ctx);
            if let Some(candidate) = main.as_ref().or(candidates.first()) {
                if let Some(file_id) =
                    super_target_of_main(request, &self.lib_entries_of(request), candidate, ctx)
                {
                    if !found.contains(&file_id) {
                        found.push(file_id);
                    }
                }
            }
            if let Some(file_id) = self.path_loaded_parent_module(request, ctx) {
                if !found.contains(&file_id) {
                    found.push(file_id);
                }
            }
        }
        if request.kind == RustImportKind::ModDeclaration
            && request.path_overrides.iter().any(Option::is_none)
        {
            let main = self.main_candidate(request, ctx);
            for candidate in main.iter().chain(&candidates) {
                if let Some(file_id) =
                    included_mod_alternative(request, &self.lib_entries_of(request), candidate, ctx)
                {
                    if !found.contains(&file_id) {
                        found.push(file_id);
                    }
                }
            }
        }
        if found.is_empty() && request.kind == RustImportKind::SuperRelative {
            found.extend(self.parent_module_file(request, ctx));
        }
        found
    }
}

#[derive(Clone)]
struct Request {
    from_rel: RootRelativePath,
    from_abs: PathBuf,
    module_path: String,
    kind: RustImportKind,
    path_overrides: Vec<Option<String>>,
    with_lib_entries: bool,
}

#[derive(Debug, Clone)]
struct Candidate {
    info: Arc<CrateInfo>,
    workspace_crates: Arc<HashMap<String, PathBuf>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleFolder {
    OfDeclaringFile,
    OfLoadingFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CandidateSet {
    Main,
    New,
    MainDependenciesFirst,
}

impl RustReducer {
    fn request(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Result<Request, SpecifierResolution> {
        if !is_rust_source(from_file) {
            return Err(SpecifierResolution::Skip);
        }

        let (from_rel, from_abs) = if from_file.is_absolute() {
            let rel = RootRelativePath::from_absolute(from_file, ctx.root)
                .ok_or(SpecifierResolution::Unresolved)?;
            (rel, from_file.to_path_buf())
        } else {
            let rel = RootRelativePath::new(from_file.to_string_lossy().into_owned());
            let abs = ctx.root.join(from_file);
            (rel, abs)
        };

        let from_file_id = FileId::from_root_relative(&from_rel, ctx.interner);
        let fact = ctx
            .facts
            .get(from_file_id)
            .ok_or(SpecifierResolution::Unresolved)?;

        let kind_map: Option<HashMap<String, String>> = fact.annotations.get(&RUST_KIND);
        let kind = match kind_map
            .as_ref()
            .and_then(|m| m.get(specifier))
            .map(String::as_str)
        {
            Some("ModDeclaration") => RustImportKind::ModDeclaration,
            Some("CrateRelative") => RustImportKind::CrateRelative,
            Some("SuperRelative") => RustImportKind::SuperRelative,
            Some("SelfRelative") => RustImportKind::SelfRelative,
            Some("ExternCrate") => RustImportKind::ExternCrate,
            Some("ExternCrateDecl") => RustImportKind::ExternCrateDecl,
            Some("MacroUse") => RustImportKind::MacroUse,
            _ => return Err(SpecifierResolution::Unresolved),
        };

        let path_override_map: Option<HashMap<String, Vec<String>>> =
            fact.annotations.get(&RUST_PATH_OVERRIDE);
        let module_path = specifier
            .strip_suffix(GLOB_SPECIFIER_SUFFIX)
            .unwrap_or(specifier)
            .to_owned();
        let path_overrides = path_override_map
            .as_ref()
            .and_then(|m| m.get(&module_path))
            .filter(|entries| !entries.is_empty())
            .map_or_else(
                || vec![None],
                |entries| {
                    entries
                        .iter()
                        .map(|entry| (!entry.is_empty()).then(|| entry.clone()))
                        .collect()
                },
            );

        Ok(Request {
            from_rel,
            from_abs,
            module_path,
            kind,
            path_overrides,
            with_lib_entries: false,
        })
    }

    fn parent_module_file(
        &self,
        request: &Request,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
        let candidate = self
            .main_candidate(request, ctx)
            .or_else(|| self.new_candidates(request, ctx).into_iter().next())?;
        let mut resolves = false;
        for folder in self.module_folders(request, ctx) {
            for path_override in &request.path_overrides {
                resolves |= self.resolve_candidate(
                    request,
                    path_override.as_deref(),
                    &candidate,
                    folder,
                    ctx,
                ) != SpecifierResolution::Unresolved;
            }
        }
        if resolves {
            return None;
        }
        let resolver = RustResolver::new(
            candidate.info.crate_root.clone(),
            candidate.info.crate_src_dir.clone(),
            Arc::clone(&candidate.workspace_crates),
            DepScope::Prod,
        )
        .with_target_roots(candidate.info.target_roots.clone())
        .with_lib_entries(self.lib_entries_of(request));
        let path = resolver.module_file_of_item(
            &request.module_path,
            &request.from_abs,
            request.kind,
            ctx.vfs,
        )?;
        let rel = RootRelativePath::from_absolute(&normalize_path(&path), ctx.root)?;
        Some(FileId::from_root_relative(&rel, ctx.interner))
    }

    fn lookup_of_main(&self, ctx: &ReducerContext<'_>) -> &MainLookup {
        self.main_lookup
            .get_or_init(|| MainLookup::build(ctx.root, ctx.topology, ctx.vfs))
    }

    fn member_topology(&self, ctx: &ReducerContext<'_>) -> &WorkspaceTopology {
        self.member_topology
            .get_or_init(|| topology_with_member_packages(ctx.root, ctx.topology, ctx.vfs))
    }

    fn main_candidate(&self, request: &Request, ctx: &ReducerContext<'_>) -> Option<Candidate> {
        let lookup = self.lookup_of_main(ctx);
        let info = lookup
            .crate_map
            .find_owning_crate(request.from_rel.as_str())?;
        self.cached_candidates(CandidateSet::Main, info, || {
            let mut workspace_crates: HashMap<String, PathBuf> =
                lookup.topology_crates.iter().cloned().collect();
            add_dependencies(&mut workspace_crates, info);
            vec![Candidate {
                info: Arc::clone(info),
                workspace_crates: Arc::new(workspace_crates),
            }]
        })
        .pop()
    }

    fn cached_candidates(
        &self,
        set: CandidateSet,
        info: &Arc<CrateInfo>,
        build: impl FnOnce() -> Vec<Candidate>,
    ) -> Vec<Candidate> {
        self.candidates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((set, Arc::as_ptr(info) as usize))
            .or_insert_with(build)
            .clone()
    }

    fn new_candidates(&self, request: &Request, ctx: &ReducerContext<'_>) -> Vec<Candidate> {
        let member_topology = self.member_topology(ctx);
        let crate_map = self.crate_map.get_or_init(|| {
            CrateMap::build(
                ctx.root,
                member_topology,
                &build_cargo_crate_map(ctx.root, ctx.vfs),
                ctx.vfs,
                false,
            )
        });
        let Some(info) = self.owning_crate(crate_map, &request.from_rel, &request.from_abs, ctx)
        else {
            return Vec::new();
        };
        self.cached_candidates(CandidateSet::New, &info, || {
            build_new_candidates(&info, topology_crates(ctx.root, member_topology))
        })
    }

    fn main_candidate_with_dependencies_first(
        &self,
        request: &Request,
        ctx: &ReducerContext<'_>,
    ) -> Option<Candidate> {
        let lookup = self.lookup_of_main(ctx);
        let info = lookup
            .crate_map
            .find_owning_crate(request.from_rel.as_str())?;
        let main = self.main_candidate(request, ctx);
        self.cached_candidates(CandidateSet::MainDependenciesFirst, info, || {
            let mut workspace_crates: HashMap<String, PathBuf> = HashMap::new();
            add_dependencies(&mut workspace_crates, info);
            for (name, dir) in &lookup.topology_crates {
                workspace_crates
                    .entry(name.clone())
                    .or_insert_with(|| dir.clone());
            }
            if main.is_some_and(|main| *main.workspace_crates == workspace_crates) {
                return Vec::new();
            }
            vec![Candidate {
                info: Arc::clone(info),
                workspace_crates: Arc::new(workspace_crates),
            }]
        })
        .pop()
    }

    fn path_loaded_files(&self, ctx: &ReducerContext<'_>) -> &Arc<HashSet<PathBuf>> {
        self.path_loaded_files
            .get_or_init(|| Arc::new(path_loaded_files(ctx.root, ctx.facts)))
    }

    fn path_loaded_parent_module(
        &self,
        request: &Request,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
        if request.module_path.split("::").next() == Some("super") {
            return None;
        }
        let (folder, name) = parent_folder_and_module_name(&request.from_abs)?;
        let path_loaded = Arc::clone(self.path_loaded_files(ctx));
        let mut parents = path_loaded
            .iter()
            .filter(|file| file.parent() == Some(folder.as_path()) && **file != request.from_abs)
            .filter_map(|file| {
                let rel = RootRelativePath::from_absolute(file, ctx.root)?;
                let file_id = FileId::from_root_relative(&rel, ctx.interner);
                let fact = ctx.facts.get(file_id)?;
                let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND)?;
                let overrides: HashMap<String, Vec<String>> = fact
                    .annotations
                    .get(&RUST_PATH_OVERRIDE)
                    .unwrap_or_default();
                let declared = kinds.get(&name).map(String::as_str) == Some("ModDeclaration");
                let redirected = overrides
                    .get(&name)
                    .is_some_and(|entries| entries.iter().any(|entry| !entry.is_empty()));
                (declared && !redirected).then_some(file_id)
            });
        let parent = parents.next()?;
        parents.next().is_none().then_some(parent)
    }

    fn module_folders(&self, request: &Request, ctx: &ReducerContext<'_>) -> Vec<ModuleFolder> {
        let mut folders = vec![ModuleFolder::OfDeclaringFile];
        if self.path_loaded_files(ctx).contains(&request.from_abs) {
            folders.push(ModuleFolder::OfLoadingFile);
        }
        folders
    }

    fn resolve_candidate(
        &self,
        request: &Request,
        path_override: Option<&str>,
        candidate: &Candidate,
        folder: ModuleFolder,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let path_loaded_files = match folder {
            ModuleFolder::OfDeclaringFile => Arc::default(),
            ModuleFolder::OfLoadingFile => Arc::clone(self.path_loaded_files(ctx)),
        };
        match candidate_resolver(candidate, path_loaded_files, &self.lib_entries_of(request))
            .resolve_with_kind(
                &request.module_path,
                &request.from_abs,
                request.kind,
                path_override,
                ctx.interner,
                ctx.vfs,
            ) {
            Ok(resolved) => source_resolution(resolved, ctx),
            Err(_) => SpecifierResolution::Unresolved,
        }
    }
}

fn included_mod_alternative(
    request: &Request,
    lib_entries: &LibEntries,
    candidate: &Candidate,
    ctx: &mut ReducerContext<'_>,
) -> Option<FileId> {
    let resolved = candidate_resolver(candidate, Arc::default(), lib_entries)
        .included_mod_declaration_alternative(
            &request.module_path,
            &request.from_abs,
            ctx.interner,
            ctx.vfs,
        )?;
    match source_resolution(resolved, ctx) {
        SpecifierResolution::Resolved { file_id } => Some(file_id),
        _ => None,
    }
}

fn super_target_of_main(
    request: &Request,
    lib_entries: &LibEntries,
    candidate: &Candidate,
    ctx: &mut ReducerContext<'_>,
) -> Option<FileId> {
    let resolved = candidate_resolver(candidate, Arc::default(), lib_entries)
        .resolve_super_relative_from_grandparent_dir(
            &request.module_path,
            &request.from_abs,
            ctx.interner,
            ctx.vfs,
        )?;
    match source_resolution(resolved, ctx) {
        SpecifierResolution::Resolved { file_id } => Some(file_id),
        _ => None,
    }
}

fn candidate_resolver(
    candidate: &Candidate,
    path_loaded_files: Arc<HashSet<PathBuf>>,
    lib_entries: &LibEntries,
) -> RustResolver {
    RustResolver::new(
        candidate.info.crate_root.clone(),
        candidate.info.crate_src_dir.clone(),
        Arc::clone(&candidate.workspace_crates),
        DepScope::Prod,
    )
    .with_target_roots(candidate.info.target_roots.clone())
    .with_path_loaded_files(path_loaded_files)
    .with_lib_entries(lib_entries.clone())
}

fn source_resolution(
    resolved: soll_resolver::types::ResolvedModule,
    ctx: &mut ReducerContext<'_>,
) -> SpecifierResolution {
    match resolved {
        soll_resolver::types::ResolvedModule::Source { path, .. } => {
            let normalized = normalize_path(&path);
            match RootRelativePath::from_absolute(&normalized, ctx.root) {
                Some(rel) => {
                    let file_id = FileId::from_root_relative(&rel, ctx.interner);
                    SpecifierResolution::Resolved { file_id }
                }
                None => SpecifierResolution::Unresolved,
            }
        }
        soll_resolver::types::ResolvedModule::External { package_name } => {
            SpecifierResolution::External { package_name }
        }
    }
}

fn build_new_candidates(info: &Arc<CrateInfo>, topology: Vec<(String, PathBuf)>) -> Vec<Candidate> {
    let mut topology_first: HashMap<String, PathBuf> = HashMap::new();
    if !info.standalone {
        topology_first.extend(topology.iter().cloned());
    }
    if let Some(name) = &info.own_name {
        topology_first.insert(name.clone(), info.crate_dir.clone());
    }
    add_dependencies(&mut topology_first, info);
    if info.standalone {
        for (name, dir) in &topology {
            topology_first
                .entry(name.clone())
                .or_insert_with(|| dir.clone());
        }
    }

    let mut dependencies_first: HashMap<String, PathBuf> = HashMap::new();
    if let Some(name) = &info.own_name {
        dependencies_first.insert(name.clone(), info.crate_dir.clone());
    }
    add_dependencies(&mut dependencies_first, info);
    for (name, dir) in topology {
        dependencies_first.entry(name).or_insert(dir);
    }

    let same = topology_first == dependencies_first;
    let mut candidates = vec![Candidate {
        info: Arc::clone(info),
        workspace_crates: Arc::new(topology_first),
    }];
    if !same {
        candidates.push(Candidate {
            info: Arc::clone(info),
            workspace_crates: Arc::new(dependencies_first),
        });
    }
    candidates
}

fn add_dependencies(workspace_crates: &mut HashMap<String, PathBuf>, info: &CrateInfo) {
    for (name, path) in info.prod_deps.iter().chain(info.dev_deps.iter()) {
        workspace_crates
            .entry(name.clone())
            .or_insert_with(|| path.clone());
    }
}

fn parent_folder_and_module_name(file: &Path) -> Option<(PathBuf, String)> {
    let folder = file.parent()?;
    if file.file_name().is_some_and(|name| name == "mod.rs") {
        let name = folder.file_name()?.to_str()?.to_owned();
        return Some((folder.parent()?.to_path_buf(), name));
    }
    let name = file.file_stem()?.to_str()?.to_owned();
    Some((folder.to_path_buf(), name))
}

fn path_loaded_files(root: &Path, facts: &soll_facts::types::FactsMap) -> HashSet<PathBuf> {
    let mut files = HashSet::new();
    for (_, fact) in facts.iter() {
        let overrides: Option<HashMap<String, Vec<String>>> =
            fact.annotations.get(&RUST_PATH_OVERRIDE);
        let Some(overrides) = overrides else {
            continue;
        };
        let declaring = root.join(fact.path.as_str());
        let Some(folder) = declaring.parent() else {
            continue;
        };
        for (specifier, entries) in &overrides {
            if specifier.starts_with(NESTED_MOD_SPECIFIER_PREFIX) {
                continue;
            }
            for entry in entries.iter().filter(|entry| !entry.is_empty()) {
                files.insert(normalize_path(&folder.join(entry)));
            }
        }
    }
    files
}
