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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{AnnotationKey, FileId, TypeTag, WorkspaceTopology};
use soll_discovery::cargo::{build_cargo_crate_map, cargo_package_metadata};
use soll_parser::rust::GLOB_SPECIFIER_SUFFIX;
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, package_name, TargetKind};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// Typed annotation key for Rust import kind annotations.
///
/// Defined locally because the parser crate's `RUST_KIND` constant is private.
/// The key name and tag must match the parser's definition exactly.
const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

/// Typed annotation key for Rust `#[path = "..."]` overrides.
///
/// Defined locally because the parser crate's `RUST_PATH_OVERRIDE` constant is
/// private. The key name and tag must match the parser's definition exactly.
const RUST_PATH_OVERRIDE: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_override", TypeTag::HashMapStringString);

// ── CrateMap ─────────────────────────────────────────────────────────────────

/// Metadata for a single Rust crate used by [`RustReducer`] during resolution.
///
/// Populated once from the workspace topology and the Cargo dependency graph.
/// Entries are keyed by a directory prefix string (root-relative) that is used
/// to find the owning crate for any given source file.
#[derive(Debug)]
struct CrateInfo {
    /// Absolute path to the crate's directory.
    crate_dir: PathBuf,

    /// `true` for a package that is not a workspace member.
    ///
    /// Such a package resolves only against its own path dependencies.
    standalone: bool,

    own_name: Option<String>,

    /// Absolute path to the crate's entry file (`src/lib.rs` or `src/main.rs`).
    ///
    /// Passed to [`RustResolver`] so it can identify the crate root (which has
    /// `src/` as its module directory rather than a sibling directory).
    crate_root: PathBuf,

    /// Absolute path to the crate's source directory (e.g. `/repo/src`).
    ///
    /// Passed to [`RustResolver`] as the starting point for `crate::…` paths.
    crate_src_dir: PathBuf,

    /// Absolute paths of all Cargo target roots of the package.
    ///
    /// Passed to [`RustResolver`] so that `mod` declarations in test, bench,
    /// example and extra binary targets resolve from the target's directory.
    target_roots: Vec<PathBuf>,

    /// Path-based production dependencies, keyed by normalised crate name.
    ///
    /// Maps crate name (underscored) → absolute path to the dependency's root
    /// directory. Only path-based deps are included; registry and git deps are
    /// excluded because they have no on-disk source to trace.
    prod_deps: HashMap<String, PathBuf>,

    /// Path-based dev dependencies, keyed by normalised crate name.
    ///
    /// Same shape as `prod_deps` but sourced from `[dev-dependencies]`.
    dev_deps: HashMap<String, PathBuf>,
}

/// Crate map used by [`RustReducer`] to locate the owning crate for any `.rs`
/// file and to build the `workspace_crates` map for the [`RustResolver`].
///
/// Entries are sorted by prefix length (longest first) so that the first match
/// in a linear scan is always the most specific owning crate, even in workspaces
/// with nested crate directories.
#[derive(Debug)]
struct CrateMap {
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
    fn build(root: &Path, topology: &WorkspaceTopology, vfs: &dyn soll_core::Vfs) -> Self {
        let cargo_map = build_cargo_crate_map(root, vfs);
        let mut entries: Vec<(String, Arc<CrateInfo>)> = Vec::new();

        for pkg in topology.packages() {
            // Resolve the crate directory as an absolute path.
            let crate_dir = if pkg.path.as_os_str().is_empty() || pkg.path == Path::new(".") {
                root.to_path_buf()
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
            let target_roots = cargo_targets(&crate_dir, vfs)
                .into_iter()
                .map(|t| t.root)
                .collect();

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
                Some(rel) if !rel.as_str().is_empty() => format!("{}/", rel.as_str()),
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
    fn find_owning_crate(&self, root_relative_path: &str) -> Option<&Arc<CrateInfo>> {
        for (prefix, info) in &self.entries {
            if prefix.is_empty() || root_relative_path.starts_with(prefix.as_str()) {
                return Some(info);
            }
        }
        None
    }
}

fn standalone_crate_info(crate_dir: &Path, vfs: &dyn soll_core::Vfs) -> Option<CrateInfo> {
    let meta = cargo_package_metadata(crate_dir, vfs)?;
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
        target_roots: targets.into_iter().map(|t| t.root).collect(),
        prod_deps: meta.prod_deps,
        dev_deps: meta.dev_deps,
    })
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

    /// Nearest package directory per source directory.
    package_dirs: Mutex<HashMap<PathBuf, Option<PathBuf>>>,

    /// Crate info per package directory that is not a workspace member.
    standalone_crates: Mutex<HashMap<PathBuf, Option<Arc<CrateInfo>>>>,
}

impl RustReducer {
    /// Creates a new instance with an empty (not yet built) crate map cache.
    pub fn new() -> Self {
        Self {
            crate_map: OnceLock::new(),
            package_dirs: Mutex::new(HashMap::new()),
            standalone_crates: Mutex::new(HashMap::new()),
        }
    }

    fn owning_crate(
        &self,
        crate_map: &CrateMap,
        from_rel: &RootRelativePath,
        from_abs: &Path,
        ctx: &ReducerContext<'_>,
    ) -> Option<Arc<CrateInfo>> {
        if crate_map.entries.is_empty() {
            return None;
        }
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
            .or_insert_with(|| standalone_crate_info(dir, ctx.vfs).map(Arc::new))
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
    ///    up the optional `"rust.path_override"` annotation for that path.
    /// 8. Build [`RustResolver`] with the owning crate's info and workspace deps.
    /// 9. Call `resolve_with_kind` and map the result.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // 1. Only handle imports originating from Rust source files.
        if !is_rust_source(from_file) {
            return SpecifierResolution::Skip;
        }

        // 2. Get or build the crate map (built once across all specifier calls).
        let crate_map = self
            .crate_map
            .get_or_init(|| CrateMap::build(ctx.root, ctx.topology, ctx.vfs));

        // 3. Derive the root-relative path and the absolute path for this file.
        //
        // `from_file` may arrive as either an absolute path (direct API callers,
        // unit tests) or a root-relative path (the pipeline's `execute_inner`
        // constructs `from_path` from `fact.path.as_str()`, which is already
        // root-relative).  We normalise to both forms so that:
        //  - `from_rel` can be used for owning-crate lookup and interner queries.
        //  - `from_abs` can be passed to [`RustResolver`], which expects an
        //    absolute path for directory operations (`parent()`, VFS probing).
        let (from_rel, from_abs) = if from_file.is_absolute() {
            // Caller passed an absolute path — compute root-relative from it.
            let rel = match RootRelativePath::from_absolute(from_file, ctx.root) {
                Some(r) => r,
                None => return SpecifierResolution::Unresolved,
            };
            (rel, from_file.to_path_buf())
        } else {
            // Caller passed a root-relative path — reconstruct the absolute path.
            let rel = RootRelativePath::new(from_file.to_string_lossy().into_owned());
            let abs = ctx.root.join(from_file);
            (rel, abs)
        };

        // 4. Find the crate that owns from_file via longest-prefix matching.
        let crate_info = match self.owning_crate(crate_map, &from_rel, &from_abs, ctx) {
            Some(info) => info,
            None => return SpecifierResolution::Unresolved,
        };

        // 5. Look up the rust.kind annotation for this specifier.
        //    The annotation is stored in parsed.annotations on the FileFact.
        let from_file_id = FileId::from_root_relative(&from_rel, ctx.interner);
        let fact = match ctx.facts.get(from_file_id) {
            Some(f) => f,
            None => return SpecifierResolution::Unresolved,
        };

        let kind_map: Option<HashMap<String, String>> = fact
            .parsed
            .annotations
            .get(&RUST_KIND)
            .or_else(|| fact.annotations.get(&RUST_KIND));

        let kind_str = kind_map
            .as_ref()
            .and_then(|m| m.get(specifier))
            .map(String::as_str);

        // 6. Parse the kind string; return Unresolved for absent or unrecognised kinds.
        let kind = match kind_str {
            Some("ModDeclaration") => RustImportKind::ModDeclaration,
            Some("CrateRelative") => RustImportKind::CrateRelative,
            Some("SuperRelative") => RustImportKind::SuperRelative,
            Some("SelfRelative") => RustImportKind::SelfRelative,
            Some("ExternCrate") => RustImportKind::ExternCrate,
            Some("ExternCrateDecl") => RustImportKind::ExternCrateDecl,
            Some("MacroUse") => RustImportKind::MacroUse,
            _ => return SpecifierResolution::Unresolved,
        };

        // 7. Read optional path_override for mod declarations with #[path = "..."].
        let path_override_map: Option<HashMap<String, String>> = fact
            .parsed
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .or_else(|| fact.annotations.get(&RUST_PATH_OVERRIDE));

        let module_path = specifier
            .strip_suffix(GLOB_SPECIFIER_SUFFIX)
            .unwrap_or(specifier);

        let path_override = path_override_map
            .as_ref()
            .and_then(|m| m.get(module_path))
            .map(String::as_str);

        // 8. Build workspace_crates map for cross-crate resolution.
        //    For Prod scope, include prod_deps; for queries from inside the crate
        //    itself, also include all workspace crates (topology packages).
        //    We include all topology packages as potential cross-crate targets
        //    so that `use beta::Foo` can resolve to beta/src/lib.rs.
        let mut workspace_crates: HashMap<String, PathBuf> = HashMap::new();

        // Include all workspace packages as potential cross-crate targets.
        for pkg in ctx
            .topology
            .packages()
            .iter()
            .filter(|_| !crate_info.standalone)
        {
            let pkg_dir = if pkg.path.as_os_str().is_empty() || pkg.path == Path::new(".") {
                ctx.root.to_path_buf()
            } else {
                ctx.root.join(&pkg.path)
            };
            let normalised = pkg.name.replace('-', "_");
            workspace_crates.insert(normalised, pkg_dir);
        }

        if let Some(name) = &crate_info.own_name {
            workspace_crates.insert(name.clone(), crate_info.crate_dir.clone());
        }

        // Supplement with path-based prod and dev deps from Cargo metadata.
        for (name, path) in &crate_info.prod_deps {
            workspace_crates
                .entry(name.clone())
                .or_insert_with(|| path.clone());
        }
        for (name, path) in &crate_info.dev_deps {
            workspace_crates
                .entry(name.clone())
                .or_insert_with(|| path.clone());
        }

        // 9. Build resolver and delegate.
        let resolver = RustResolver::new(
            crate_info.crate_root.clone(),
            crate_info.crate_src_dir.clone(),
            workspace_crates,
            DepScope::Prod,
        )
        .with_target_roots(crate_info.target_roots.clone());

        match resolver.resolve_with_kind(
            module_path,
            &from_abs,
            kind,
            path_override,
            ctx.interner,
            ctx.vfs,
        ) {
            Ok(soll_resolver::types::ResolvedModule::Source { path, .. }) => {
                // The resolver returns absolute paths. Convert to root-relative for the graph.
                let normalized = normalize_path(&path);
                match RootRelativePath::from_absolute(&normalized, ctx.root) {
                    Some(rel) => {
                        let file_id = FileId::from_root_relative(&rel, ctx.interner);
                        SpecifierResolution::Resolved { file_id }
                    }
                    None => SpecifierResolution::Unresolved,
                }
            }
            Ok(soll_resolver::types::ResolvedModule::External { package_name }) => {
                SpecifierResolution::External { package_name }
            }
            Err(_) => SpecifierResolution::Unresolved,
        }
    }
}
