//! Shared file-relative resolution utilities.
//!
//! Extracts the path-joining and normalisation logic that both
//! [`FileRelativeReducer`] and [`ExtensionProbeReducer`] need for resolving
//! relative specifiers against an importer's directory. By centralising
//! this logic, we avoid duplicating `..` traversal and `./` stripping in
//! every reducer that handles relative imports.

use std::path::Path;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::FileId;
use soll_resolver::extension_probing::{probe_script_files, probe_script_files_with_set};

use crate::reducer::types::ReducerContext;

/// Returns `true` for specifiers starting with `./` or `../`, or equal to `.` or `..`.
///
/// These are the specifiers that require file-relative resolution (joining
/// with the importer's parent directory). Bare specifiers like `"react"` or
/// `"@scope/pkg"` return `false`.
pub fn is_relative_specifier(specifier: &str) -> bool {
    specifier.starts_with("./")
        || specifier.starts_with("../")
        || specifier == "."
        || specifier == ".."
}

pub fn probe_script_target(base: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
    if let Some(set) = ctx.file_set {
        let found = probe_script_files_with_set(base, set)?;
        return Some(FileId::new(ctx.interner.intern(&found)));
    }
    let found = probe_script_files(&ctx.root.join(base), ctx.vfs)?;
    let relative = RootRelativePath::from_absolute(&normalize_path(&found), ctx.root)?;
    Some(FileId::from_root_relative(&relative, ctx.interner))
}

/// Returns `true` when `path` has the extension of a script file: `ts`, `tsx`,
/// `mts`, `cts`, `js`, `jsx`, `mjs` or `cjs`.
///
/// The TypeScript replay resolves each import of such a file. Other reducers
/// leave these importers to it.
pub fn is_script_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e,
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs"
        )
    })
}

/// Extracts the package name from a bare specifier.
///
/// - Scoped specifiers like `"@scope/name/sub"` return `"@scope/name"`.
/// - Unscoped specifiers like `"name/sub"` return `"name"`.
/// - Returns the original specifier when it has no `/` separator.
///
/// The caller must ensure `specifier` is a bare specifier (i.e.
/// [`is_relative_specifier`] is `false`); behaviour on relative input is
/// not meaningful.
pub fn bare_package_name(specifier: &str) -> &str {
    if specifier.starts_with('@') {
        // Scoped: take the first two `/`-separated segments.
        let mut parts = specifier.splitn(3, '/');
        let scope = parts.next().unwrap_or(specifier);
        match parts.next() {
            Some(name) => &specifier[..scope.len() + 1 + name.len()],
            None => specifier,
        }
    } else {
        specifier.split('/').next().unwrap_or(specifier)
    }
}

/// Resolves a relative specifier against the importer's root-relative path.
///
/// Takes a relative specifier (e.g. `./foo` or `../bar`) and the importer's
/// root-relative path (e.g. `src/bar.ts`), strips the `./` prefix, joins with
/// the importer's parent directory, normalises `..` traversals, and returns
/// the root-relative base path (without extension probing).
///
/// Returns `None` for non-relative (bare) specifiers.
///
/// # Examples
///
/// ```
/// # use std::path::Path;
/// # use soll_graph::reducer::builtins::resolve_utils::resolve_relative_base;
/// assert_eq!(
///     resolve_relative_base("./foo", Path::new("src/bar.ts")),
///     Some("src/foo".to_string()),
/// );
/// assert_eq!(
///     resolve_relative_base("../foo", Path::new("src/deep/bar.ts")),
///     Some("src/foo".to_string()),
/// );
/// assert_eq!(
///     resolve_relative_base("react", Path::new("src/bar.ts")),
///     None,
/// );
/// ```
pub fn resolve_relative_base(specifier: &str, from_file: &Path) -> Option<String> {
    if !is_relative_specifier(specifier) {
        return None;
    }

    // Strip the leading `./` prefix so that joining with the directory
    // does not produce `dir/./a` (which differs from `dir/a` in the
    // string interner). `../` traversal is preserved for correct resolution.
    let stripped = specifier.strip_prefix("./").unwrap_or(specifier);

    let dir_str = from_file.parent().and_then(|d| d.to_str()).unwrap_or("");

    if stripped.contains("..") || stripped == "." {
        // Need path normalisation for parent traversal.
        let base_path = Path::new(dir_str).join(stripped);
        let normalized = normalize_path(&base_path);
        Some(normalized.to_string_lossy().into_owned())
    } else if dir_str.is_empty() {
        // Importing from a root-level file (e.g. index.ts).
        Some(stripped.to_owned())
    } else {
        // Simple case: just join directory + stripped specifier.
        Some(format!("{dir_str}/{stripped}"))
    }
}
