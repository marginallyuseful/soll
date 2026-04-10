//! Convention-based Kotlin/JVM module resolver.
//!
//! Maps fully-qualified Kotlin import specifiers (e.g.
//! `com.example.service.UserService`) to source files on disk by converting
//! package dots to path separators and probing each configured source root.
//! Whether an import is workspace-internal or external is determined by
//! checking if any registered workspace package identifier is a prefix of
//! the import's package path.
//!
//! # Resolution algorithm
//!
//! 1. Wildcard imports (ending with `.*`) are rejected — they cannot map to
//!    a single file.
//! 2. Single-segment specifiers (no `.`) are treated as external.
//! 3. Split on the last `.` to get `(package_path, class_name)`.
//! 4. If any `workspace_package` string is a prefix of `package_path`, the
//!    import is internal: search each source root for
//!    `{source_root}/{package_path}/{class_name}.kt` via `vfs.is_file()`.
//!    - Found → `ResolvedModule::Source`.
//!    - Not found → `Err(Diagnostic { code: UnresolvedImport })`.
//! 5. Otherwise the import is external: return
//!    `ResolvedModule::External { package_name: package_path }`.

use std::path::{Path, PathBuf};

use filescope_core::error::{Diagnostic, ErrorCode};
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::vfs::Vfs;

use crate::types::{Resolve, ResolvedModule};

/// Convention-based resolver for Kotlin/JVM fully-qualified import specifiers.
///
/// Resolution is purely path-based: package separators (`.`) are converted to
/// directory separators and each configured source root is probed for a `.kt`
/// file matching the class name. No build-system or classpath metadata is
/// consulted.
///
/// # Construction
///
/// ```ignore
/// let resolver = KotlinResolver::new(
///     vec![PathBuf::from("src/main/kotlin")],
///     vec!["com.mycompany".to_string()],
/// );
/// ```
#[derive(Debug)]
pub struct KotlinResolver {
    /// Ordered list of source roots to probe when looking for `.kt` files.
    ///
    /// Roots are tried in order; the first root that contains the candidate
    /// path wins. Paths may be relative (e.g. `src/main/kotlin`) and will be
    /// used as-is when constructing candidate paths for `vfs.is_file()`.
    source_roots: Vec<PathBuf>,

    /// Fully-qualified package prefixes that identify workspace-internal code.
    ///
    /// An import is considered internal when any element of this list is a
    /// prefix of the import's package path (e.g. `"com.example"` matches
    /// `"com.example.service.UserService"`).
    workspace_packages: Vec<String>,
}

impl KotlinResolver {
    /// Creates a new `KotlinResolver` with the given source roots and
    /// workspace package prefixes.
    ///
    /// `source_roots` are probed in order during file lookup. Provide them
    /// from highest to lowest priority (e.g. `src/main/kotlin` before
    /// `src/generated/kotlin`).
    ///
    /// `workspace_packages` are dot-separated package prefixes that mark an
    /// import as workspace-internal, e.g. `["com.mycompany"]`.
    pub fn new(source_roots: Vec<PathBuf>, workspace_packages: Vec<String>) -> Self {
        Self {
            source_roots,
            workspace_packages,
        }
    }

    /// Returns `true` when any workspace package prefix matches `package_path`.
    ///
    /// A prefix `p` matches `package_path` when `package_path == p` or
    /// `package_path` starts with `p.` (to avoid false prefix matches such as
    /// `"com.ex"` matching `"com.example"`).
    ///
    /// When `workspace_packages` is empty, all packages are considered internal
    /// (single-project mode without explicit workspace topology).
    fn is_workspace_internal(&self, package_path: &str) -> bool {
        if self.workspace_packages.is_empty() {
            return true;
        }
        self.workspace_packages.iter().any(|prefix| {
            package_path == prefix || package_path.starts_with(&format!("{}.", prefix))
        })
    }
}

impl Resolve for KotlinResolver {
    /// Resolves a fully-qualified Kotlin import specifier to a [`ResolvedModule`].
    ///
    /// See the [module-level documentation](self) for the full resolution
    /// algorithm. The `from_file` parameter provides context for error messages
    /// but is not used in path computation.
    fn resolve(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        // 1. Reject wildcard imports — they cannot map to a single source file.
        if specifier.ends_with(".*") {
            return Err(Diagnostic::new(
                ErrorCode::UnresolvedImport,
                format!(
                    "wildcard import '{}' cannot be resolved to a single file",
                    specifier
                ),
            )
            .with_file(from_file.display().to_string()));
        }

        // 2. Split into package path and class name on the last `.`.
        //    A specifier with no `.` is treated as external (single global name).
        let (package_path, class_name) = match specifier.rfind('.') {
            Some(pos) => (&specifier[..pos], &specifier[pos + 1..]),
            None => {
                // Single-segment specifier — no package, treat as external.
                return Ok(ResolvedModule::External {
                    package_name: specifier.to_string(),
                });
            }
        };

        // 3. Decide workspace-internal vs external.
        if !self.is_workspace_internal(package_path) {
            return Ok(ResolvedModule::External {
                package_name: package_path.to_string(),
            });
        }

        // 4. Build the relative sub-path: "com/example/service/UserService.kt"
        let subpath = format!("{}/{}.kt", package_path.replace('.', "/"), class_name,);

        // 5. Probe each source root in order.
        for root in &self.source_roots {
            let candidate: PathBuf = root.join(&subpath);
            if vfs.is_file(&candidate) {
                // Intern the absolute candidate path as a placeholder FileId.
                // The KotlinReducer (the only caller) discards this FileId and
                // re-derives a proper root-relative one from `path` using
                // `RootRelativePath::from_absolute`. We use `FileId::new` here
                // (bypassing the root-relative assertion) because the path at
                // this level is absolute — we don't have access to the workspace
                // root to strip it.
                let file_id = FileId::new(interner.intern(candidate.to_string_lossy().as_ref()));
                return Ok(ResolvedModule::Source {
                    file_id,
                    path: candidate,
                });
            }
        }

        // 6. No source root contained the file — unresolved workspace import.
        Err(Diagnostic::new(
            ErrorCode::UnresolvedImport,
            format!(
                "could not find source file for '{}' (looked for '{}')",
                specifier, subpath,
            ),
        )
        .with_file(from_file.display().to_string()))
    }
}
