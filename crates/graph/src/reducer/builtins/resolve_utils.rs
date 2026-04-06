//! Shared file-relative resolution utilities.
//!
//! Extracts the path-joining and normalisation logic that both
//! [`FileRelativeReducer`] and [`ExtensionProbeReducer`] need for resolving
//! relative specifiers against an importer's directory. By centralising
//! this logic, we avoid duplicating `..` traversal and `./` stripping in
//! every reducer that handles relative imports.

use std::path::Path;

use filescope_core::path::normalize_path;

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
/// # use filescope_graph::reducer::builtins::resolve_utils::resolve_relative_base;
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
