//! TypeScript module resolver.
//!
//! Implements the [`Resolve`](crate::types::Resolve) trait using
//! TypeScript `bundler` resolution semantics: extension probing,
//! `package.json` `exports`/`main`, and workspace protocol resolution.

use std::path::{Path, PathBuf};

use filescope_core::error::{Diagnostic, ErrorCode};
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::workspace::WorkspaceTopology;

use crate::extension_probing::probe_extensions;
use crate::types::{Resolve, ResolvedModule};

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
/// when neither is available.
pub fn resolve_workspace_package(specifier: &str, topology: &WorkspaceTopology) -> Option<PathBuf> {
    let pkg = topology.find_by_name(specifier)?;
    let entry = pkg.source_entry.as_ref().or(pkg.main_entry.as_ref());
    Some(match entry {
        Some(e) => pkg.path.join(e),
        None => pkg.path.clone(),
    })
}

/// Full TypeScript module resolver.
///
/// Handles three categories of import specifiers:
/// 1. **Relative** (`./` or `../`) — resolved via extension probing.
/// 2. **Workspace package** — resolved via the workspace topology.
/// 3. **External** — marked as third-party with no filesystem resolution.
pub struct TypeScriptResolver {
    topology: WorkspaceTopology,
}

impl TypeScriptResolver {
    /// Creates a resolver with the given workspace topology for package
    /// lookups.
    pub fn new(topology: WorkspaceTopology) -> Self {
        Self { topology }
    }
}

impl Resolve for TypeScriptResolver {
    fn resolve(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
    ) -> Result<ResolvedModule, Diagnostic> {
        // 1. Relative specifier — extension probing.
        if specifier.starts_with("./") || specifier.starts_with("../") {
            let base_dir = from_file.parent().unwrap_or(Path::new("."));
            let resolved_base = base_dir.join(specifier);
            if let Some(path) = probe_extensions(&resolved_base) {
                let path = normalize_path(&path);
                let file_id = FileId::new(interner.intern(path.to_string_lossy().as_ref()));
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

        // 2. Workspace package — topology lookup.
        if let Some(path) = resolve_workspace_package(specifier, &self.topology) {
            let file_id = FileId::new(interner.intern(path.to_string_lossy().as_ref()));
            return Ok(ResolvedModule::Source { file_id, path });
        }

        // 3. External package.
        Ok(ResolvedModule::External {
            package_name: specifier.to_string(),
        })
    }
}

/// Normalizes a path by resolving `.` and `..` components without touching
/// the filesystem (unlike `canonicalize`, which resolves symlinks and
/// requires the path to exist).
fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                components.pop();
            }
            Component::CurDir => {}
            c => components.push(c),
        }
    }
    components.iter().collect()
}
