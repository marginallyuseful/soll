//! TypeScript module resolver.
//!
//! Implements the [`Resolve`](crate::types::Resolve) trait using
//! TypeScript `bundler` resolution semantics: extension probing,
//! `package.json` `exports`/`main`, and workspace protocol resolution.

use std::path::{Path, PathBuf};

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::ids::FileId;
use soll_core::interner::Interner;
use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::vfs::Vfs;
use soll_core::workspace::WorkspaceTopology;

use crate::extension_probing::probe_extensions;
use crate::import_trace::{ImportSite, ImportTrace, UnresolvedImport, UnresolvedReason};
use crate::tsconfig::TsconfigStore;
use crate::types::{PackageJson, Resolve, ResolvedModule};

#[derive(Debug, PartialEq, Eq)]
pub enum WorkspaceImport {
    Source { file_id: FileId, path: PathBuf },
    Missing(UnresolvedReason),
}

pub fn resolve_workspace_import(
    specifier: &str,
    topology: &WorkspaceTopology,
    root: &Path,
    interner: &mut Interner,
    vfs: &dyn Vfs,
) -> Option<WorkspaceImport> {
    if let Some(path) = resolve_workspace_package(specifier, topology, vfs) {
        let rel =
            RootRelativePath::from_absolute(&path, root).expect("resolved path must be under root");
        let file_id = FileId::from_root_relative(&rel, interner);
        return Some(WorkspaceImport::Source { file_id, path });
    }
    match resolve_workspace_subpath(specifier, topology, root, interner, vfs)? {
        ResolvedModule::Source { file_id, path } => Some(WorkspaceImport::Source { file_id, path }),
        ResolvedModule::External { .. } => None,
    }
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
/// `main_entry` (from `main` field). Falls back to the package directory
/// when neither is available. Strips `./` prefix from entry values before
/// joining. Verifies source_entry file existence and falls back to
/// main_entry if the source file does not exist on disk.
pub fn resolve_workspace_package(
    specifier: &str,
    topology: &WorkspaceTopology,
    vfs: &dyn Vfs,
) -> Option<PathBuf> {
    let pkg = topology.find_by_name(specifier)?;

    // Try source_entry first, verify existence via VFS.
    if let Some(entry) = &pkg.source_entry {
        let clean = strip_dot_slash(entry);
        let path = pkg.path.join(clean);
        if vfs.is_file(&path) {
            return Some(path);
        }
    }

    // Fall back to main_entry.
    if let Some(entry) = &pkg.main_entry {
        let clean = strip_dot_slash(entry);
        let path = pkg.path.join(clean);
        if vfs.is_file(&path) {
            return Some(path);
        }
    }

    // Final fallback: package directory itself.
    Some(pkg.path.clone())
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
        match self.resolve(site.specifier, site.file, interner, vfs) {
            Ok(ResolvedModule::Source { file_id, path }) => ImportTrace::Traced { file_id, path },
            Ok(ResolvedModule::External { package_name }) => ImportTrace::External { package_name },
            Err(_) => ImportTrace::Untraced(UnresolvedImport {
                file: site.file.display().to_string(),
                specifier: site.specifier.to_string(),
                span: None,
                location: None,
                reason: UnresolvedReason::RelativeTargetMissing,
            }),
        }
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
        // 1. Relative specifier — extension probing.
        // Bare `"."` (current directory) is treated the same as `"./"` and
        // resolves to `index.ts` / `index.tsx` in the importing file's directory.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            let base_dir = from_file.parent().unwrap_or(Path::new("."));
            let resolved_base = normalize_path(&base_dir.join(specifier));
            if let Some(path) = probe_extensions(&resolved_base, vfs) {
                let path = normalize_path(&path);
                let rel = RootRelativePath::from_absolute(&path, &self.root)
                    .expect("resolved path must be under root");
                let file_id = FileId::from_root_relative(&rel, interner);
                return Ok(ResolvedModule::Source { file_id, path });
            }
            return Err(Diagnostic::new(
                ErrorCode::UnresolvedImport,
                format!(
                    "cannot resolve '{}' from '{}'",
                    specifier,
                    from_file.display()
                ),
            )
            .with_file(from_file.display().to_string()));
        }

        // 1.5. tsconfig paths — alias expansion.
        if let Some(store) = &self.tsconfig_store {
            if let Some(config) = store.paths_for_file(from_file, vfs) {
                let candidates = config.resolve_candidates(specifier);
                for candidate in candidates {
                    if let Some(path) = probe_extensions(&candidate, vfs) {
                        let path = normalize_path(&path);
                        let rel = RootRelativePath::from_absolute(&path, &self.root)
                            .expect("resolved path must be under root");
                        let file_id = FileId::from_root_relative(&rel, interner);
                        return Ok(ResolvedModule::Source { file_id, path });
                    }
                }
            }
        }

        // 2. Workspace package — exact name match.
        if let Some(path) = resolve_workspace_package(specifier, &self.topology, vfs) {
            let rel = RootRelativePath::from_absolute(&path, &self.root)
                .expect("resolved path must be under root");
            let file_id = FileId::from_root_relative(&rel, interner);
            return Ok(ResolvedModule::Source { file_id, path });
        }

        // 3. Workspace package subpath — e.g. `@scope/pkg/sub/path`.
        if let Some(resolved) =
            resolve_workspace_subpath(specifier, &self.topology, &self.root, interner, vfs)
        {
            return Ok(resolved);
        }

        // 4. External package.
        Ok(ResolvedModule::External {
            package_name: specifier.to_string(),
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

/// Resolves a workspace package subpath import like `@scope/pkg/adapters/fetch`.
///
/// Splits the specifier into a package name prefix and subpath, then:
/// 1. Looks up the package in the workspace topology.
/// 2. Tries resolving via the package's `exports` field — types-only first,
///    then general export resolution.
/// 3. Falls back to filesystem probing relative to the package root.
/// 4. Returns `None` if nothing resolves (caller falls through to External).
///
/// The `root` parameter is the workspace root used to derive root-relative
/// [`FileId`]s from resolved paths. All filesystem access goes through the
/// provided [`Vfs`] implementation.
fn resolve_workspace_subpath(
    specifier: &str,
    topology: &WorkspaceTopology,
    root: &Path,
    interner: &mut Interner,
    vfs: &dyn Vfs,
) -> Option<ResolvedModule> {
    let (pkg_name, subpath) = split_package_subpath(specifier)?;
    let pkg = topology.find_by_name(pkg_name)?;

    // Try exports map: look up `./subpath` (exports keys use `./` prefix).
    let pkg_json_path = pkg.path.join("package.json");
    if let Ok(pkg_json) = PackageJson::from_path(&pkg_json_path, vfs) {
        let exports_key = format!("./{subpath}");
        // Prefer types-only export (source), then fall back to general export.
        let exported = pkg_json
            .resolve_export_types_only(&exports_key)
            .or_else(|| pkg_json.resolve_export(&exports_key));
        if let Some(exported) = exported {
            let target = pkg.path.join(strip_dot_slash(&exported));
            if let Some(path) = probe_extensions(&target, vfs) {
                let path = normalize_path(&path);
                let rel = RootRelativePath::from_absolute(&path, root)
                    .expect("resolved path must be under root");
                let file_id = FileId::from_root_relative(&rel, interner);
                return Some(ResolvedModule::Source { file_id, path });
            }
        }
    }

    // Fallback: filesystem probe relative to package root.
    let target = pkg.path.join(subpath);
    if let Some(path) = probe_extensions(&target, vfs) {
        let path = normalize_path(&path);
        let rel =
            RootRelativePath::from_absolute(&path, root).expect("resolved path must be under root");
        let file_id = FileId::from_root_relative(&rel, interner);
        return Some(ResolvedModule::Source { file_id, path });
    }

    None
}
