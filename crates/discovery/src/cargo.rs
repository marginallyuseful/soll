//! Cargo workspace discovery and dependency mapping.
//!
//! Parses `Cargo.toml` at the workspace root to produce a [`WorkspaceTopology`]
//! for Rust Cargo projects. Implements the [`WorkspaceDiscovery`] trait from
//! `soll-core`.
//!
//! Also exposes [`build_cargo_crate_map`] which extracts per-crate dependency
//! information (prod deps, dev deps, non-standard lib paths) for use by the
//! import graph reducer.
//!
//! # Supported project layouts
//!
//! 1. **Single crate** — `Cargo.toml` with a `[package]` section and no
//!    `[workspace]` section. Normalised to a one-member topology rooted at `"."`.
//!
//! 2. **Regular workspace** — `Cargo.toml` with `[workspace]` and a `members`
//!    list. Each member path is resolved relative to the root, and the member's
//!    own `Cargo.toml` is parsed for the crate name.
//!
//! 3. **Virtual workspace** — `Cargo.toml` with `[workspace]` but no
//!    `[package]`. Treated identically to a regular workspace.
//!
//! 4. **Glob members** — `members` patterns containing `*` (e.g. `"crates/*"`)
//!    are expanded via `vfs.read_dir()`. Only subdirectories that contain a
//!    `Cargo.toml` are included.
//!
//! # Entry points
//!
//! For each discovered crate, the implementation checks, in order:
//! - `src/lib.rs` — sets `source_entry` when present.
//! - `src/main.rs` — sets `main_entry` when `src/lib.rs` is absent.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::cargo_legacy::legacy_cargo_topology;
use cargo_toml::{Dependency, DepsSet, Manifest};
use soll_core::{
    error::DiagnosticBag,
    path::normalize_path,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};

// ── Dependency mapping types ──────────────────────────────────────────────────

/// Per-crate metadata extracted from `Cargo.toml` dependency sections.
///
/// Produced by [`build_cargo_crate_map`] for every crate in the workspace.
/// The reducer (RUST-010) consumes this to resolve `use` paths across crate
/// boundaries.
///
/// All map keys use Cargo's code-name convention: hyphens are normalised to
/// underscores (e.g. `soll-core` → `soll_core`).
#[derive(Debug, Default)]
pub struct CrateMetadata {
    /// Path dependencies from `[dependencies]`, keyed by the local (code) name.
    ///
    /// Only path-based entries are included; registry and git dependencies are
    /// excluded because they have no on-disk source to trace.
    /// Values are absolute, canonicalised paths to the dependency crate directory.
    pub prod_deps: HashMap<String, PathBuf>,

    /// Path dependencies from `[dev-dependencies]`, keyed by the local (code) name.
    ///
    /// Populated identically to `prod_deps` but from the `[dev-dependencies]`
    /// section. Dev-only dependencies appear here and not in `prod_deps`.
    pub dev_deps: HashMap<String, PathBuf>,

    /// Non-standard library source path from `[lib] path = "..."`, if present.
    ///
    /// `None` when the crate uses the conventional `src/lib.rs` location.
    /// When set, the resolver should use this path instead of the default.
    pub lib_path: Option<String>,
}

/// Map from normalised crate name to its [`CrateMetadata`].
///
/// Keyed by the underscore-normalised crate name (hyphens replaced with
/// underscores). Built by [`build_cargo_crate_map`] and consumed by the
/// import graph reducer to resolve cross-crate dependencies.
///
/// Exposes a thin wrapper around `HashMap` with helpers for common operations.
#[derive(Debug, Default)]
pub struct CargoCrateMap {
    /// Inner map from normalised crate name to metadata.
    inner: HashMap<String, CrateMetadata>,
}

impl CargoCrateMap {
    /// Creates an empty crate map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Looks up metadata by normalised crate name.
    ///
    /// Returns `None` when no entry exists for the given name.
    pub fn get(&self, name: &str) -> Option<&CrateMetadata> {
        self.inner.get(name)
    }

    /// Returns the number of crates in the map.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when the map contains no crates.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Inserts a crate entry by normalised name.
    pub(crate) fn insert(&mut self, name: String, meta: CrateMetadata) {
        self.inner.insert(name, meta);
    }
}

// ── Public API ────────────────────────────────────────────────────────────────

/// Builds a [`CargoCrateMap`] for all crates reachable from `root`.
///
/// Reads the root `Cargo.toml` via `vfs`, discovers workspace members (or
/// treats the root as a single crate), and for each member parses its
/// `Cargo.toml` to extract `[dependencies]`, `[dev-dependencies]`, and
/// the optional `[lib] path`.
///
/// Only path-based dependencies are included in the maps; registry and git
/// dependencies are skipped. Relative paths are resolved to absolute paths
/// anchored at the crate directory.
///
/// Returns an empty map (not an error) on any parse failure so that callers
/// can safely probe without aborting.
pub fn build_cargo_crate_map(root: &Path, vfs: &dyn Vfs) -> CargoCrateMap {
    let mut map = CargoCrateMap::new();
    let workspace_dependencies = read_manifest(&root.join("Cargo.toml"), vfs)
        .and_then(|manifest| manifest.workspace)
        .map(|workspace| workspace.dependencies)
        .unwrap_or_default();
    for crate_dir in cargo_member_dirs(root, vfs).unwrap_or_default() {
        let Some((name, mut meta)) = read_package_metadata(&crate_dir, vfs) else {
            continue;
        };
        if let Some(manifest) = read_manifest(&crate_dir.join("Cargo.toml"), vfs) {
            add_inherited_path_deps(
                &mut meta.prod_deps,
                &manifest.dependencies,
                &workspace_dependencies,
                root,
            );
            add_inherited_path_deps(
                &mut meta.dev_deps,
                &manifest.dev_dependencies,
                &workspace_dependencies,
                root,
            );
        }
        map.insert(name, meta);
    }
    map
}

fn add_inherited_path_deps(
    map: &mut HashMap<String, PathBuf>,
    deps: &DepsSet,
    workspace_dependencies: &DepsSet,
    root: &Path,
) {
    for (name, dependency) in deps {
        if !matches!(dependency, Dependency::Inherited(_)) {
            continue;
        }
        let Some(Dependency::Detailed(detail)) = workspace_dependencies.get(name) else {
            continue;
        };
        let Some(path) = detail.path.as_deref() else {
            continue;
        };
        map.entry(normalise_name(name))
            .or_insert_with(|| normalize_path(&root.join(path)));
    }
}

/// Returns the absolute directories of the packages that belong to the Cargo workspace at `root`.
///
/// Follows Cargo's membership rule:
/// - A manifest without `[workspace]` has the root package as its only member.
/// - `members` entries are literal paths or globs, and `**` matches directories at any
///   depth. A literal entry is always a member.
/// - `exclude` entries are literal paths. A glob entry or a path dependency below an
///   excluded path is not a member, unless a literal `members` entry contains it.
/// - The root package is a member.
/// - Every path dependency of a member (also in `[dev-dependencies]`,
///   `[build-dependencies]`, target tables and `[workspace.dependencies]` through
///   `workspace = true`) that lies below the root is a member, unless excluded.
///
/// The root package comes first when it is not named in `members`. Returns `None`
/// when `root` has no manifest, the manifest is unparsable, or it has neither
/// `[package]` nor `[workspace]`.
pub fn cargo_member_dirs(root: &Path, vfs: &dyn Vfs) -> Option<Vec<PathBuf>> {
    let root_manifest = read_manifest(&root.join("Cargo.toml"), vfs)?;
    let root = normalize_path(root);
    let Some(workspace) = &root_manifest.workspace else {
        return root_manifest.package.as_ref().map(|_| vec![root]);
    };

    let literal: Vec<PathBuf> = workspace
        .members
        .iter()
        .filter(|member| !has_glob(member))
        .map(|member| normalize_path(&root.join(member)))
        .collect();
    let excluded: Vec<PathBuf> = workspace
        .exclude
        .iter()
        .map(|path| normalize_path(&root.join(path)))
        .collect();
    let is_excluded = |dir: &Path| {
        excluded.iter().any(|path| dir.starts_with(path))
            && !literal.iter().any(|member| dir.starts_with(member))
    };

    let mut members: Vec<PathBuf> = Vec::new();
    for pattern in &workspace.members {
        for dir in expand_member_pattern(&root, pattern, vfs) {
            if !is_excluded(&dir) && is_package_dir(&dir, vfs) && !members.contains(&dir) {
                members.push(dir);
            }
        }
    }
    if root_manifest.package.is_some() && !members.contains(&root) {
        members.insert(0, root.clone());
    }

    let mut next = 0;
    while next < members.len() {
        let dir = members[next].clone();
        next += 1;
        let Some(manifest) = read_manifest(&dir.join("Cargo.toml"), vfs) else {
            continue;
        };
        for path in path_dependencies(&manifest, &dir, &root, &root_manifest) {
            if path.starts_with(&root)
                && !members.contains(&path)
                && !is_excluded(&path)
                && is_package_dir(&path, vfs)
            {
                members.push(path);
            }
        }
    }
    Some(members)
}

pub fn cargo_default_member_packages(root: &Path, vfs: &dyn Vfs) -> Vec<WorkspacePackage> {
    cargo_default_member_dirs(root, vfs)
        .map(|dirs| packages_of_dirs(root, &dirs, vfs))
        .unwrap_or_default()
}

fn cargo_default_member_dirs(root: &Path, vfs: &dyn Vfs) -> Option<Vec<PathBuf>> {
    let manifest = read_manifest(&root.join("Cargo.toml"), vfs)?;
    let normalized = normalize_path(root);
    let patterns = manifest
        .workspace
        .as_ref()
        .map(|workspace| workspace.default_members.as_slice())
        .unwrap_or_default();
    if !patterns.is_empty() {
        return Some(
            patterns
                .iter()
                .flat_map(|pattern| expand_member_pattern(&normalized, pattern, vfs))
                .map(|dir| normalize_path(&dir))
                .collect(),
        );
    }
    match manifest.package {
        Some(_) => Some(vec![normalized]),
        None => cargo_member_dirs(root, vfs),
    }
}

pub fn cargo_root_has_workspace(root: &Path, vfs: &dyn Vfs) -> bool {
    read_manifest(&root.join("Cargo.toml"), vfs)
        .is_some_and(|manifest| manifest.workspace.is_some())
}

pub fn cargo_filter_member_dirs(root: &Path, vfs: &dyn Vfs) -> Option<Vec<PathBuf>> {
    let own = cargo_member_dirs(root, vfs)?;
    let root_manifest = read_manifest(&root.join("Cargo.toml"), vfs)?;
    if root_manifest.workspace.is_some() {
        return Some(own);
    }
    let root = normalize_path(root);
    let parent = root.ancestors().skip(1).find(|dir| {
        read_manifest(&dir.join("Cargo.toml"), vfs)
            .is_some_and(|manifest| manifest.workspace.is_some())
    });
    Some(
        parent
            .and_then(|dir| cargo_member_dirs(dir, vfs))
            .filter(|dirs| dirs.contains(&root))
            .unwrap_or(own),
    )
}

pub fn cargo_filter_member_names(root: &Path, vfs: &dyn Vfs) -> Option<HashSet<String>> {
    let dirs = cargo_filter_member_dirs(root, vfs)?;
    Some(
        dirs.iter()
            .filter_map(|dir| read_manifest(&dir.join("Cargo.toml"), vfs)?.package)
            .map(|package| package.name().to_owned())
            .collect(),
    )
}

fn has_glob(pattern: &str) -> bool {
    pattern.contains(['*', '?', '['])
}

fn is_package_dir(dir: &Path, vfs: &dyn Vfs) -> bool {
    read_manifest(&dir.join("Cargo.toml"), vfs).is_some_and(|manifest| manifest.package.is_some())
}

/// Expands one `members` entry into absolute directories, one glob per path component.
///
/// A component `**` matches the directory itself and every directory below it,
/// except at the end of the pattern, where it matches only the directories below.
/// It follows a symlinked directory, as Cargo does, and skips a directory that is
/// already one of its own ancestors, so a symlink loop ends.
fn expand_member_pattern(root: &Path, pattern: &str, vfs: &dyn Vfs) -> Vec<PathBuf> {
    let components: Vec<&str> = pattern
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect();
    let start = if pattern.starts_with('/') {
        PathBuf::from("/")
    } else {
        root.to_path_buf()
    };
    let mut dirs = vec![start];
    for (index, component) in components.iter().enumerate() {
        if !has_glob(component) {
            dirs = dirs.into_iter().map(|dir| dir.join(component)).collect();
            continue;
        }
        if *component == "**" {
            let is_last = index + 1 == components.len();
            let mut matched = Vec::new();
            for dir in &dirs {
                if !is_last && vfs.is_dir(dir) {
                    matched.push(dir.clone());
                }
                let mut ancestors = vec![canonical_dir(dir)];
                collect_descendant_dirs(dir, vfs, &mut ancestors, &mut matched);
            }
            dirs = matched;
            continue;
        }
        let Ok(glob) = glob::Pattern::new(component) else {
            return Vec::new();
        };
        let mut matched = Vec::new();
        for dir in &dirs {
            let Ok(mut entries) = vfs.read_dir(dir) else {
                continue;
            };
            entries.sort();
            matched.extend(entries.into_iter().filter(|entry| {
                vfs.is_dir(entry)
                    && entry
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| glob.matches(name))
            }));
        }
        dirs = matched;
    }
    dirs.iter().map(|dir| normalize_path(dir)).collect()
}

pub fn canonical_dir(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

fn collect_descendant_dirs(
    dir: &Path,
    vfs: &dyn Vfs,
    ancestors: &mut Vec<PathBuf>,
    found: &mut Vec<PathBuf>,
) {
    let Ok(mut entries) = vfs.read_dir(dir) else {
        return;
    };
    entries.sort();
    for entry in entries {
        if !vfs.is_dir(&entry) {
            continue;
        }
        let canonical = canonical_dir(&entry);
        if ancestors.contains(&canonical) {
            continue;
        }
        found.push(entry.clone());
        ancestors.push(canonical);
        collect_descendant_dirs(&entry, vfs, ancestors, found);
        ancestors.pop();
    }
}

/// Returns the normalised directories of all path dependencies of `manifest`.
fn path_dependencies(
    manifest: &Manifest,
    dir: &Path,
    root: &Path,
    root_manifest: &Manifest,
) -> Vec<PathBuf> {
    let mut sets: Vec<&DepsSet> = vec![
        &manifest.dependencies,
        &manifest.dev_dependencies,
        &manifest.build_dependencies,
    ];
    for target in manifest.target.values() {
        sets.extend([
            &target.dependencies,
            &target.dev_dependencies,
            &target.build_dependencies,
        ]);
    }
    let workspace_dependencies = root_manifest.workspace.as_ref().map(|w| &w.dependencies);

    let mut paths = Vec::new();
    for (name, dependency) in sets.into_iter().flatten() {
        match dependency {
            Dependency::Detailed(detail) => {
                if let Some(path) = detail.path.as_deref() {
                    paths.push(normalize_path(&dir.join(path)));
                }
            }
            Dependency::Inherited(_) => {
                let inherited = workspace_dependencies.and_then(|deps| deps.get(name));
                if let Some(Dependency::Detailed(detail)) = inherited {
                    if let Some(path) = detail.path.as_deref() {
                        paths.push(normalize_path(&root.join(path)));
                    }
                }
            }
            Dependency::Simple(_) => {}
        }
    }
    paths
}

// ── Internal helpers ──────────────────────────────────────────────────────────

/// Normalises a crate name by replacing hyphens with underscores.
///
/// Cargo converts hyphens to underscores in `use` and `extern crate`
/// statements (e.g. `soll-core` → `soll_core`). This normalisation
/// ensures map keys match the identifiers used in source code.
pub(crate) fn normalise_name(name: &str) -> String {
    name.replace('-', "_")
}

/// Reads the manifest of `crate_dir` and returns the normalised crate name and its metadata.
///
/// Returns `None` when the manifest is missing, unparsable or has no `[package]` table.
fn read_package_metadata(crate_dir: &Path, vfs: &dyn Vfs) -> Option<(String, CrateMetadata)> {
    let manifest = read_manifest(&crate_dir.join("Cargo.toml"), vfs)?;
    let package = manifest.package.as_ref()?;
    let meta = extract_crate_metadata(crate_dir, &manifest)?;
    Some((normalise_name(package.name()), meta))
}

/// Returns the path dependencies and the library path of the package in `crate_dir`.
///
/// Used for a package that is not a workspace member, for example a standalone
/// crate below the root. Returns `None` when `crate_dir` holds no package manifest.
pub fn cargo_package_metadata(
    crate_dir: &Path,
    root: &Path,
    vfs: &dyn Vfs,
) -> Option<CrateMetadata> {
    let manifest = read_manifest(&crate_dir.join("Cargo.toml"), vfs)?;
    manifest.package.as_ref()?;
    let mut meta = extract_crate_metadata(crate_dir, &manifest)?;
    add_further_path_dependencies(&mut meta, &manifest, crate_dir, root, vfs);
    Some(meta)
}

fn add_further_path_dependencies(
    meta: &mut CrateMetadata,
    manifest: &Manifest,
    crate_dir: &Path,
    root: &Path,
    vfs: &dyn Vfs,
) {
    let mut prod_sets: Vec<&DepsSet> = vec![&manifest.dependencies, &manifest.build_dependencies];
    let mut dev_sets: Vec<&DepsSet> = vec![&manifest.dev_dependencies];
    for target in manifest.target.values() {
        prod_sets.extend([&target.dependencies, &target.build_dependencies]);
        dev_sets.push(&target.dev_dependencies);
    }
    let mut workspace = InheritedWorkspace::new(crate_dir, root, manifest, vfs);
    for set in prod_sets {
        add_path_dependencies(&mut meta.prod_deps, set, crate_dir, &mut workspace);
    }
    for set in dev_sets {
        add_path_dependencies(&mut meta.dev_deps, set, crate_dir, &mut workspace);
    }
}

fn add_path_dependencies(
    map: &mut HashMap<String, PathBuf>,
    deps: &DepsSet,
    crate_dir: &Path,
    workspace: &mut InheritedWorkspace<'_>,
) {
    for (name, path) in collect_path_deps(deps, crate_dir) {
        map.entry(name).or_insert(path);
    }
    for (name, dep) in deps {
        if matches!(dep, Dependency::Inherited(_)) {
            if let Some(path) = workspace.path_of(name) {
                map.entry(normalise_name(name)).or_insert(path);
            }
        }
    }
}

struct InheritedWorkspace<'a> {
    crate_dir: &'a Path,
    root: &'a Path,
    manifest: &'a Manifest,
    vfs: &'a dyn Vfs,
    found: Option<Option<(PathBuf, Manifest)>>,
}

impl<'a> InheritedWorkspace<'a> {
    fn new(crate_dir: &'a Path, root: &'a Path, manifest: &'a Manifest, vfs: &'a dyn Vfs) -> Self {
        Self {
            crate_dir,
            root,
            manifest,
            vfs,
            found: None,
        }
    }

    fn path_of(&mut self, name: &str) -> Option<PathBuf> {
        let (dir, manifest) = self
            .found
            .get_or_insert_with(|| {
                if self.manifest.workspace.is_some() {
                    return Some((self.crate_dir.to_path_buf(), self.manifest.clone()));
                }
                let root = self.root;
                let above = self.crate_dir.ancestors().skip(1);
                above
                    .take_while(|dir| dir.starts_with(root))
                    .find_map(|dir| {
                        let manifest = read_manifest(&dir.join("Cargo.toml"), self.vfs)?;
                        manifest
                            .workspace
                            .is_some()
                            .then(|| (dir.to_path_buf(), manifest))
                    })
            })
            .as_ref()?;
        let workspace = manifest.workspace.as_ref()?;
        match workspace.dependencies.get(name)? {
            Dependency::Detailed(detail) => detail
                .path
                .as_deref()
                .map(|path| normalize_path(&dir.join(path))),
            _ => None,
        }
    }
}

pub(crate) fn read_manifest(path: &Path, vfs: &dyn Vfs) -> Option<Manifest> {
    let content = vfs.read_to_string(path).ok()?;
    if !content.contains("_dependencies") {
        return Manifest::from_str(&content).ok();
    }
    let mut table: toml::Table = content.parse().ok()?;
    hyphenate_dependency_tables(&mut table);
    if let Some(targets) = table.get_mut("target").and_then(toml::Value::as_table_mut) {
        targets
            .iter_mut()
            .filter_map(|(_, target)| target.as_table_mut())
            .for_each(hyphenate_dependency_tables);
    }
    Manifest::from_str(&toml::to_string(&table).ok()?).ok()
}

fn hyphenate_dependency_tables(table: &mut toml::Table) {
    for kind in ["dev", "build"] {
        if let Some(dependencies) = table.remove(&format!("{kind}_dependencies")) {
            table
                .entry(format!("{kind}-dependencies"))
                .or_insert(dependencies);
        }
    }
}

/// Extracts [`CrateMetadata`] from a parsed `Manifest`, relative to `crate_dir`.
///
/// Returns `None` only when the manifest has no `[package]` section (nested
/// virtual workspace — silently ignored).
pub(crate) fn extract_crate_metadata(
    crate_dir: &Path,
    manifest: &Manifest,
) -> Option<CrateMetadata> {
    let prod_deps = collect_path_deps(&manifest.dependencies, crate_dir);
    let dev_deps = collect_path_deps(&manifest.dev_dependencies, crate_dir);
    let lib_path = manifest.lib.as_ref().and_then(|lib| lib.path.clone());

    Some(CrateMetadata {
        prod_deps,
        dev_deps,
        lib_path,
    })
}

/// Extracts path-based dependency entries from a `[dependencies]` section.
///
/// For each entry:
/// - `Dependency::Simple` (version string only) — skipped; no path to resolve.
/// - `Dependency::Detailed` with `path = "..."` — included; the path is
///   resolved relative to `crate_dir` and canonicalised with `normalize_path`.
/// - `Dependency::Detailed` without a path — skipped (registry or git dep).
/// - `Dependency::Inherited` — skipped (workspace inheritance; path is in the
///   root manifest, not the member, so we cannot resolve it here).
///
/// When a `package` key is present the local alias is used as the map key
/// (e.g. `my_serde = { package = "serde", path = "../serde" }` → key `my_serde`).
/// Otherwise the dependency name from the TOML table key is used.
fn collect_path_deps(deps: &DepsSet, crate_dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();

    for (dep_name, dep) in deps {
        let detail = match dep {
            Dependency::Detailed(detail) => detail,
            // Simple version string or inherited workspace dep — no local path.
            _ => continue,
        };

        let path_str = match detail.path.as_deref() {
            Some(p) => p,
            // Detailed dep without a path (registry or git with extra flags).
            None => continue,
        };

        // The local (code) name is the TOML key, not the `package` field.
        // Cargo uses the TOML key as the crate name in `use` statements when
        // a `package` renaming is in effect.
        let local_name = normalise_name(dep_name);

        // Resolve relative to the crate directory and normalise the path.
        let resolved = soll_core::path::normalize_path(&crate_dir.join(path_str));
        map.insert(local_name, resolved);
    }

    map
}

/// Cargo workspace discovery implementation.
///
/// Reads `Cargo.toml` from the workspace root and builds a
/// [`WorkspaceTopology`] containing one entry per discovered Rust crate.
///
/// Returns an empty topology (not an error) when no `Cargo.toml` exists or
/// when the file cannot be parsed, enabling language auto-detection to safely
/// probe for Rust projects without aborting the discovery chain.
#[derive(Debug)]
pub struct CargoWorkspaceDiscovery;

impl WorkspaceDiscovery for CargoWorkspaceDiscovery {
    /// Discovers all Cargo crates under `root` and returns the workspace topology.
    ///
    /// Reads `root/Cargo.toml` via `vfs`, parses it with the `cargo_toml`
    /// crate, and expands workspace members (including glob patterns) into
    /// [`WorkspacePackage`] entries.
    ///
    /// All filesystem access goes through `vfs` — no `std::fs` calls are made.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        Ok(legacy_cargo_topology(root, vfs))
    }
}

pub fn cargo_member_packages(root: &Path, vfs: &dyn Vfs) -> Vec<WorkspacePackage> {
    cargo_member_dirs(root, vfs)
        .map(|dirs| packages_of_dirs(root, &dirs, vfs))
        .unwrap_or_default()
}

fn packages_of_dirs(root: &Path, dirs: &[PathBuf], vfs: &dyn Vfs) -> Vec<WorkspacePackage> {
    let normalized_root = normalize_path(root);
    dirs.iter()
        .filter_map(|dir| {
            let rel_path = dir.strip_prefix(&normalized_root).ok()?;
            let rel_path = if rel_path.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                rel_path.to_path_buf()
            };
            parse_member_manifest(root, &rel_path, &dir.join("Cargo.toml"), vfs)
        })
        .collect()
}

/// Parses a member's `Cargo.toml` and constructs a [`WorkspacePackage`].
///
/// Returns `None` when the file cannot be read or parsed, or when the manifest
/// contains no `[package]` section (which would indicate a nested virtual
/// workspace — an unsupported case that is safely ignored).
pub(crate) fn parse_member_manifest(
    root: &Path,
    rel_path: &Path,
    manifest_path: &Path,
    vfs: &dyn Vfs,
) -> Option<WorkspacePackage> {
    let content = vfs.read_to_string(manifest_path).ok()?;
    let manifest: Manifest = Manifest::from_str(&content).ok()?;
    let package = manifest.package.as_ref()?;
    Some(build_package(
        package.name(),
        rel_path.to_path_buf(),
        root,
        vfs,
    ))
}

fn is_root_path(path: &Path) -> bool {
    path.components()
        .all(|c| matches!(c, std::path::Component::CurDir))
}

/// Constructs a [`WorkspacePackage`] and probes for conventional entry points.
///
/// Checks `src/lib.rs` first (sets `source_entry`), then falls back to
/// `src/main.rs` (sets `main_entry`). The `crate_root` is the absolute path
/// to the crate directory; `rel_path` is its path relative to the workspace root.
pub(crate) fn build_package(
    name: &str,
    rel_path: PathBuf,
    workspace_root: &Path,
    vfs: &dyn Vfs,
) -> WorkspacePackage {
    // Resolve the absolute path to this crate's directory.
    let abs_crate_root = if is_root_path(&rel_path) {
        workspace_root.to_path_buf()
    } else {
        workspace_root.join(&rel_path)
    };

    let lib_rs = abs_crate_root.join("src/lib.rs");
    let main_rs = abs_crate_root.join("src/main.rs");

    let (source_entry, main_entry) = if vfs.is_file(&lib_rs) {
        // src/lib.rs takes priority: set source_entry, leave main_entry empty.
        (Some("src/lib.rs".to_string()), None)
    } else if vfs.is_file(&main_rs) {
        // Only src/main.rs exists: set main_entry.
        (None, Some("src/main.rs".to_string()))
    } else {
        (None, None)
    };

    WorkspacePackage {
        name: name.to_string(),
        path: rel_path,
        main_entry,
        source_entry,
    }
}
