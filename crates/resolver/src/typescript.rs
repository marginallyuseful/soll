//! TypeScript module resolver.
//!
//! Implements the [`Resolve`](crate::types::Resolve) trait using
//! TypeScript `bundler` resolution semantics: extension probing,
//! `package.json` `exports`/`main`, and workspace protocol resolution.

use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::error::Diagnostic;
use soll_core::ids::FileId;
use soll_core::interner::Interner;
use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::vfs::Vfs;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};

use crate::extension_probing::probe_extensions;
use crate::import_trace::{ImportSite, ImportTrace, UnresolvedImport, UnresolvedReason};
use crate::tsconfig::TsconfigStore;
use crate::types::{PackageJson, Resolve, ResolvedModule};
use crate::workspace_util::probe_source_entry;

#[derive(Debug, PartialEq, Eq)]
pub enum WorkspaceImport {
    Source { file_id: FileId, path: PathBuf },
    Missing(UnresolvedReason),
}

#[derive(Debug, Default)]
pub struct PackageManifests {
    parsed: FxHashMap<PathBuf, Option<PackageJson>>,
}

impl PackageManifests {
    fn of(&mut self, package: &WorkspacePackage, vfs: &dyn Vfs) -> Option<&PackageJson> {
        if !self.parsed.contains_key(&package.path) {
            let manifest = PackageJson::from_path(&package.path.join("package.json"), vfs).ok();
            self.parsed.insert(package.path.clone(), manifest);
        }
        self.parsed.get(&package.path)?.as_ref()
    }
}

pub fn resolve_workspace_import(
    specifier: &str,
    topology: &WorkspaceTopology,
    root: &Path,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    discovered_files: Option<&FxHashSet<String>>,
) -> Option<WorkspaceImport> {
    resolve_workspace_import_with_manifests(
        specifier,
        topology,
        root,
        interner,
        vfs,
        discovered_files,
        &mut PackageManifests::default(),
    )
}

pub fn resolve_workspace_import_with_manifests(
    specifier: &str,
    topology: &WorkspaceTopology,
    root: &Path,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    discovered_files: Option<&FxHashSet<String>>,
    manifests: &mut PackageManifests,
) -> Option<WorkspaceImport> {
    let discovered_only = discovered_files.map(|discovered| DiscoveredFilesOnly {
        discovered,
        root,
        disk: vfs,
    });
    let vfs: &dyn Vfs = match &discovered_only {
        Some(discovered_only) => discovered_only,
        None => vfs,
    };
    let (package, path, missing): (_, _, fn(String) -> UnresolvedReason) =
        match topology.find_by_name(specifier) {
            Some(package) => (
                package,
                workspace_package_entry(package, vfs, manifests),
                |package| UnresolvedReason::WorkspaceEntryMissing { package },
            ),
            None => {
                let (package_name, subpath) = split_package_subpath(specifier)?;
                let package = topology.find_by_name(package_name)?;
                (
                    package,
                    resolve_workspace_subpath(package, subpath, vfs, manifests),
                    |package| UnresolvedReason::WorkspaceSubpathMissing { package },
                )
            }
        };
    let source = path.and_then(|path| {
        let rel = RootRelativePath::from_absolute(&path, root)?;
        let file_id = FileId::from_root_relative(&rel, interner);
        Some(WorkspaceImport::Source { file_id, path })
    });
    Some(source.unwrap_or_else(|| WorkspaceImport::Missing(missing(package.name.clone()))))
}

struct DiscoveredFilesOnly<'a> {
    discovered: &'a FxHashSet<String>,
    root: &'a Path,
    disk: &'a dyn Vfs,
}

impl Vfs for DiscoveredFilesOnly<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.disk.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.disk.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        RootRelativePath::from_absolute(&normalize_path(path), self.root)
            .is_some_and(|relative| self.discovered.contains(relative.as_str()))
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.disk.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.disk.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.disk.file_size(path)
    }
}

/// Query parameters that Vite reads from an import specifier to select how
/// the target file is loaded.
const VITE_QUERY_PARAMETERS: &[&str] = &[
    "url",
    "raw",
    "worker",
    "sharedworker",
    "inline",
    "no-inline",
    "init",
];

/// Removes a Vite query suffix (`?url`, `?raw`, `?worker`, `?sharedworker`,
/// `?inline`, `?no-inline`, `?init`, or a
/// `&`-joined combination such as `?worker&inline`) from an import specifier.
///
/// The query selects how the bundler loads the file; the import still
/// depends on the file itself, so resolution must use the path without the
/// query. A relative specifier loses any query and any hash. A bare specifier with
/// another query is returned unchanged and stays subject to the normal
/// unresolved-import report.
pub fn strip_vite_query(specifier: &str) -> &str {
    if specifier.starts_with("./") || specifier.starts_with("../") {
        return match specifier.find(['?', '#']) {
            Some(at) if at > 0 => &specifier[..at],
            _ => specifier,
        };
    }
    match specifier.split_once('?') {
        Some((path, query))
            if !path.is_empty()
                && query
                    .split('&')
                    .all(|parameter| VITE_QUERY_PARAMETERS.contains(&parameter)) =>
        {
            path
        }
        _ => specifier,
    }
}

/// Resolves an `exports` target path to an existing file.
///
/// Extension probing runs first so that a target with a source counterpart
/// (`./lib/main.js` next to `lib/main.ts`) resolves to the source file. When
/// probing finds nothing, a target that names an existing file exactly (a
/// JSON file, a plain JavaScript module) resolves to that file. `vfs` decides
/// which files exist: with a discovered file set, build output that git
/// ignores does not.
fn existing_export_target(target: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    probe_extensions(target, vfs).or_else(|| vfs.is_file(target).then(|| target.to_path_buf()))
}

/// Strips the `./` prefix from an entry point path if present.
///
/// Package.json `exports` fields commonly use `./` prefixes (e.g.
/// `"./src/index.ts"`). When joining with a package directory path,
/// this prefix produces non-canonical paths like `packages/server/./src/index.ts`.
/// This helper normalizes them before joining.
fn strip_dot_slash(entry: &str) -> &str {
    entry.strip_prefix("./").unwrap_or(entry)
}

/// Resolves a workspace package name to its local filesystem path.
///
/// Looks up `package_name` in the topology and returns the package
/// directory path. All workspace protocol variants (`workspace:*`,
/// `workspace:^`, `workspace:~`) resolve identically — version
/// semantics are irrelevant for source-level resolution.
pub fn resolve_workspace_specifier(
    package_name: &str,
    topology: &WorkspaceTopology,
) -> Option<PathBuf> {
    topology
        .find_by_name(package_name)
        .map(|pkg| pkg.path.clone())
}

/// Resolves a bare specifier (e.g. `@scope/logger`) to its entry point
/// within the workspace.
///
/// Prefers `source_entry` (from `types`/`typings` or source probing) over
/// `main_entry` (from `main` field). Strips `./` prefix from entry values
/// before joining. Verifies source_entry file existence and falls back to
/// main_entry if the source file does not exist on disk. When neither names
/// an existing file, the root target of the `exports` field is tried, which
/// covers a plain-string `exports` and a root export without a `types`
/// condition. When the declared entries name build output that does not
/// exist, the source file next to a declared entry is tried (`lib/main.js`
/// to `lib/main.ts`), then the conventional source entries such as
/// `src/index.ts`. Returns `None` when no entry file exists: a package
/// directory is not a resolved file.
pub fn resolve_workspace_package(
    specifier: &str,
    topology: &WorkspaceTopology,
    vfs: &dyn Vfs,
) -> Option<PathBuf> {
    let pkg = topology.find_by_name(specifier)?;
    workspace_package_entry(pkg, vfs, &mut PackageManifests::default())
}

fn workspace_package_entry(
    pkg: &WorkspacePackage,
    vfs: &dyn Vfs,
    manifests: &mut PackageManifests,
) -> Option<PathBuf> {
    let declared: Vec<PathBuf> = [&pkg.source_entry, &pkg.main_entry]
        .into_iter()
        .flatten()
        .map(|entry| pkg.path.join(strip_dot_slash(entry)))
        .collect();

    declared
        .iter()
        .find(|entry| vfs.is_file(entry))
        .cloned()
        .or_else(|| exported_root_target(pkg, vfs, manifests))
        .or_else(|| {
            declared
                .iter()
                .find_map(|entry| probe_extensions(entry, vfs))
                .map(|path| normalize_path(&path))
        })
        .or_else(|| probe_source_entry(&pkg.path, vfs).map(|entry| pkg.path.join(entry)))
}

fn exported_root_target(
    pkg: &WorkspacePackage,
    vfs: &dyn Vfs,
    manifests: &mut PackageManifests,
) -> Option<PathBuf> {
    let exported = manifests.of(pkg, vfs)?.resolve_export(".")?;
    existing_export_target(&pkg.path.join(strip_dot_slash(&exported)), vfs)
        .map(|path| normalize_path(&path))
}

/// Full TypeScript module resolver.
///
/// Handles four categories of import specifiers:
/// 1. **Relative** (`./` or `../`) — resolved via extension probing.
/// 2. **tsconfig paths** — alias expansion via `compilerOptions.paths`.
/// 3. **Workspace package** — resolved via the workspace topology.
/// 4. **External** — marked as third-party with no filesystem resolution.
pub struct TypeScriptResolver {
    topology: WorkspaceTopology,
    /// Workspace root used to derive root-relative [`FileId`]s from resolved
    /// absolute (or root-anchored relative) paths. All resolved paths must be
    /// stripped to root-relative before interning.
    root: PathBuf,
    /// Optional tsconfig paths store for alias resolution. When present,
    /// bare specifiers are checked against tsconfig `paths` before falling
    /// through to workspace package lookup.
    tsconfig_store: Option<TsconfigStore>,
}

impl TypeScriptResolver {
    /// Creates a resolver with workspace topology only (no tsconfig paths).
    ///
    /// The `root` parameter is the workspace root directory. All resolved
    /// file paths are stripped to root-relative before being interned as
    /// [`FileId`]s, ensuring identity across the pipeline.
    ///
    /// Bare specifiers that don't match a workspace package are classified
    /// as external. Use [`with_tsconfig`](Self::with_tsconfig) to enable
    /// path alias resolution.
    pub fn new(topology: WorkspaceTopology, root: PathBuf) -> Self {
        Self {
            topology,
            root,
            tsconfig_store: None,
        }
    }

    /// Creates a resolver with both workspace topology and tsconfig paths.
    ///
    /// The `root` parameter is the workspace root directory. All resolved
    /// file paths are stripped to root-relative before being interned as
    /// [`FileId`]s.
    ///
    /// Path aliases from `tsconfig.json` are resolved after relative imports
    /// and before workspace package lookup, matching TypeScript's resolution
    /// order.
    pub fn with_tsconfig(
        topology: WorkspaceTopology,
        root: PathBuf,
        tsconfig_store: TsconfigStore,
    ) -> Self {
        Self {
            topology,
            root,
            tsconfig_store: Some(tsconfig_store),
        }
    }

    pub fn trace(
        &self,
        site: &ImportSite<'_>,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> ImportTrace {
        match self.resolve_module(site.specifier, site.file, interner, vfs) {
            Ok(ResolvedModule::Source { file_id, path }) => ImportTrace::Traced { file_id, path },
            Ok(ResolvedModule::External { package_name }) => ImportTrace::External { package_name },
            Err(reason) => {
                let source = site.span.and_then(|_| vfs.read_to_string(site.file).ok());
                ImportTrace::Untraced(UnresolvedImport::at_site(site, source.as_deref(), reason))
            }
        }
    }

    fn resolve_module(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, UnresolvedReason> {
        let specifier = strip_vite_query(specifier);
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            let base_dir = from_file.parent().unwrap_or(Path::new("."));
            let resolved_base = normalize_path(&base_dir.join(specifier));
            let path = probe_extensions(&resolved_base, vfs)
                .ok_or(UnresolvedReason::RelativeTargetMissing)?;
            return Ok(self.source_module(normalize_path(&path), interner));
        }

        if let Some(store) = &self.tsconfig_store {
            if let Some(config) = store.paths_for_file(from_file, vfs) {
                for candidate in config.resolve_candidates(specifier) {
                    if let Some(path) = probe_extensions(&candidate, vfs) {
                        return Ok(self.source_module(normalize_path(&path), interner));
                    }
                }
            }
        }

        match resolve_workspace_import(specifier, &self.topology, &self.root, interner, vfs, None) {
            Some(WorkspaceImport::Source { file_id, path }) => {
                Ok(ResolvedModule::Source { file_id, path })
            }
            Some(WorkspaceImport::Missing(reason)) => Err(reason),
            None => Ok(ResolvedModule::External {
                package_name: specifier.to_string(),
            }),
        }
    }

    fn source_module(&self, path: PathBuf, interner: &mut Interner) -> ResolvedModule {
        let rel = RootRelativePath::from_absolute(&path, &self.root)
            .expect("resolved path must be under root");
        let file_id = FileId::from_root_relative(&rel, interner);
        ResolvedModule::Source { file_id, path }
    }
}

impl Resolve for TypeScriptResolver {
    fn resolve(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        self.resolve_module(specifier, from_file, interner, vfs)
            .map_err(|reason| {
                let site = ImportSite {
                    file: from_file,
                    specifier,
                    span: None,
                };
                UnresolvedImport::at_site(&site, None, reason).to_diagnostic()
            })
    }
}

/// Splits a bare specifier into a workspace package name prefix and a subpath suffix.
///
/// For scoped packages (`@scope/name/sub/path`), splits after the second `/` segment.
/// For unscoped packages (`name/sub/path`), splits after the first `/` segment.
/// Returns `None` if the specifier has no subpath (i.e. is an exact package name).
fn split_package_subpath(specifier: &str) -> Option<(&str, &str)> {
    if let Some(rest) = specifier.strip_prefix('@') {
        // Scoped: @scope/name/sub → split after second `/`
        let second_slash = rest
            .find('/')
            .and_then(|i| rest[i + 1..].find('/').map(|j| i + 1 + j));
        second_slash.map(|pos| {
            let split = pos + 1; // +1 for the '@' prefix
            (&specifier[..split], &specifier[split + 1..])
        })
    } else {
        // Unscoped: name/sub → split after first `/`
        specifier
            .find('/')
            .map(|pos| (&specifier[..pos], &specifier[pos + 1..]))
    }
}

/// Resolves the subpath of a workspace package import like `@scope/pkg/adapters/fetch`.
///
/// 1. Tries the package's `exports` field: types-only first, then general
///    export resolution. A target that names an existing file exactly (for
///    example a JSON file) resolves to that file.
/// 2. Falls back to filesystem probing relative to the package root. A
///    subpath that names an existing file exactly (for example a CSS file)
///    resolves to that file.
/// 3. Returns `None` if no file exists. The caller reports the import as
///    unresolved, not as external.
///
/// All filesystem access goes through the provided [`Vfs`] implementation.
fn resolve_workspace_subpath(
    pkg: &WorkspacePackage,
    subpath: &str,
    vfs: &dyn Vfs,
    manifests: &mut PackageManifests,
) -> Option<PathBuf> {
    if let Some(pkg_json) = manifests.of(pkg, vfs) {
        let exports_key = format!("./{subpath}");
        let exported = pkg_json
            .resolve_export_types_only(&exports_key)
            .or_else(|| pkg_json.resolve_export(&exports_key));
        if let Some(exported) = exported {
            let target = pkg.path.join(strip_dot_slash(&exported));
            if let Some(path) = existing_export_target(&target, vfs) {
                return Some(normalize_path(&path));
            }
        }
    }

    existing_export_target(&pkg.path.join(subpath), vfs).map(|path| normalize_path(&path))
}
