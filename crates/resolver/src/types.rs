use std::collections::HashMap;
use std::path::{Path, PathBuf};

use soll_core::json::{entries_in_specified_file_order, sorted_entries};
use soll_core::vfs::Vfs;
use soll_core::{Diagnostic, ErrorCode, FileId, Interner};

/// The outcome of resolving an import specifier.
///
/// Distinguishes between workspace source files (which participate in the
/// import graph) and external third-party packages (which are leaf nodes
/// with no further resolution).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedModule {
    /// A source file inside the workspace, identified by its interned
    /// [`FileId`] and the resolved filesystem path.
    Source { file_id: FileId, path: PathBuf },
    /// A third-party package that lives outside the workspace.
    /// No filesystem resolution is performed — only the package name
    /// is recorded.
    External { package_name: String },
}

/// Language-agnostic trait for resolving an import specifier to a concrete
/// module.
///
/// Implementations provide language-specific resolution logic (e.g.
/// TypeScript `bundler` resolution, Rust module paths). The trait is
/// object-safe so resolvers can be used behind `dyn Resolve`. All
/// filesystem access goes through the provided [`Vfs`] reference.
pub trait Resolve {
    /// Resolves `specifier` as seen from `from_file` and returns either a
    /// workspace source file or an external package marker.
    ///
    /// Filesystem access goes through the provided [`Vfs`] trait object,
    /// enabling in-memory testing without touching the real disk.
    fn resolve(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic>;
}

/// Parsed representation of a `package.json` manifest.
///
/// Captures the fields relevant to module resolution: `name`, `main`,
/// `exports`, and dependency maps. Other fields are ignored.
#[derive(Debug, Clone)]
pub struct PackageJson {
    /// The `"name"` field, if present.
    pub name: Option<String>,
    /// The `"main"` entry point, if present.
    pub main: Option<String>,
    /// The `"types"` (or `"typings"`) field, if present.
    /// When both `"types"` and `"typings"` are declared, `"types"` wins.
    pub types: Option<String>,
    /// The `"exports"` field, if present. See [`ExportsField`] for the
    /// recursive structure.
    pub exports: Option<ExportsField>,
    /// The `"imports"` field, if present. Uses the same recursive
    /// [`ExportsField`] structure as `exports`. Keys are `#`-prefixed
    /// subpath import specifiers (Node.js subpath imports).
    pub imports: Option<ExportsField>,
    /// Production dependencies (`"dependencies"`).
    pub dependencies: HashMap<String, String>,
    /// Development dependencies (`"devDependencies"`).
    pub dev_dependencies: HashMap<String, String>,
}

/// Recursive representation of a `package.json` `"exports"` field.
///
/// The `exports` field can be a plain string, a map of conditions or
/// subpaths to nested export values, or an array of fallback entries.
/// This enum mirrors the JSON structure faithfully so that resolution
/// logic can walk it without loss of information.
#[derive(Debug, Clone)]
pub enum ExportsField {
    /// A single export path string, e.g. `"./dist/index.js"`.
    String(String),
    /// A map of condition keys or subpath patterns to nested export
    /// values, e.g. `{ ".": { "import": "…", "require": "…" } }`.
    Map(HashMap<String, ExportsField>),
    /// An ordered array of fallback export entries.
    Array(Vec<ExportsField>),
    /// Explicit JSON `null` value — used in export map exclusion patterns,
    /// e.g. `"./internal/*": null` to block resolution of internal paths.
    Null,
}

impl PackageJson {
    /// Reads and parses a `package.json` file via the given [`Vfs`].
    ///
    /// Returns an [`IoError`](ErrorCode::IoError) diagnostic if the file
    /// cannot be read, or a [`MalformedPackageJson`](ErrorCode::MalformedPackageJson)
    /// diagnostic if the JSON is invalid. Filesystem access goes through
    /// the provided [`Vfs`] trait object, enabling in-memory testing.
    pub fn from_path(path: &Path, vfs: &dyn Vfs) -> Result<Self, Diagnostic> {
        let content = vfs.read_to_string(path).map_err(|e| {
            Diagnostic::new(
                ErrorCode::IoError,
                format!("failed to read {}: {}", path.display(), e),
            )
            .with_file(path.display().to_string())
        })?;

        let raw: serde_json::Value = serde_json::from_str(&content).map_err(|e| {
            Diagnostic::new(
                ErrorCode::MalformedPackageJson,
                format!("invalid JSON in {}: {}", path.display(), e),
            )
            .with_file(path.display().to_string())
        })?;

        let name = raw.get("name").and_then(|v| v.as_str()).map(String::from);
        let main = raw.get("main").and_then(|v| v.as_str()).map(String::from);
        let types = raw
            .get("types")
            .or_else(|| raw.get("typings"))
            .and_then(|v| v.as_str())
            .map(String::from);
        let exports = raw.get("exports").map(parse_exports_field);
        let imports = raw.get("imports").map(parse_exports_field);
        let dependencies = parse_string_map(raw.get("dependencies"));
        let dev_dependencies = parse_string_map(raw.get("devDependencies"));

        Ok(Self {
            name,
            main,
            types,
            exports,
            imports,
            dependencies,
            dev_dependencies,
        })
    }

    /// Returns the package entry point, preferring `main` over `exports["."]`.
    ///
    /// The target repo declares `"main": "src/index.ts"` for source-level
    /// entry points. When `main` is absent, falls back to the `exports`
    /// field's root entry (`"."`).
    pub fn entry_point(&self) -> Option<String> {
        if let Some(main) = &self.main {
            return Some(main.clone());
        }
        self.exports
            .as_ref()
            .and_then(|e| resolve_exports_value(e, "."))
    }

    /// Resolves a subpath through the `exports` field.
    ///
    /// For a string exports value, only `"."` matches. For a map, the
    /// subpath is looked up as a key. Conditional exports are resolved
    /// by preferring `import`, then `default`. Wildcard pattern keys
    /// (containing `*`) are matched after exact key lookup fails.
    pub fn resolve_export(&self, subpath: &str) -> Option<String> {
        self.exports
            .as_ref()
            .and_then(|e| resolve_exports_value(e, subpath))
    }

    /// Returns the source-preferred entry point for this package.
    ///
    /// Checks (in order): top-level `"types"` field, then `exports["."]["types"]`
    /// condition (including nested `"import"` / `"require"` / `"default"` branches).
    /// Returns `None` when no source entry is declared — callers should fall back
    /// to source probing or `entry_point()`.
    pub fn source_entry_point(&self) -> Option<String> {
        if let Some(types) = &self.types {
            return Some(types.clone());
        }
        self.exports
            .as_ref()
            .and_then(|e| resolve_exports_types_only(e, "."))
    }

    /// Resolves a subpath through the `exports` field, looking only at
    /// `"types"` conditions (including nested ones inside `"import"` /
    /// `"require"` / `"default"` branches). Wildcard pattern keys are
    /// matched after exact key lookup fails.
    ///
    /// Returns `None` when the subpath has no types condition — callers
    /// should fall back to [`resolve_export()`](Self::resolve_export) for
    /// general export resolution.
    pub fn resolve_export_types_only(&self, subpath: &str) -> Option<String> {
        self.exports
            .as_ref()
            .and_then(|e| resolve_exports_types_only(e, subpath))
    }

    /// Resolves a `#`-prefixed specifier through the `imports` field.
    ///
    /// Delegates to [`resolve_imports_value`] which reuses the same map/wildcard
    /// resolution logic as `exports`. Returns `None` when the `imports` field
    /// is absent or the specifier does not match any key.
    pub fn resolve_import(&self, specifier: &str) -> Option<String> {
        self.imports
            .as_ref()
            .and_then(|e| resolve_imports_value(e, specifier))
    }

    /// Resolves a `#`-prefixed specifier through the `imports` field,
    /// looking only at `"types"` conditions (including nested ones inside
    /// `"import"` / `"require"` / `"default"` branches).
    ///
    /// Returns `None` when the specifier has no types condition — callers
    /// should fall back to [`resolve_import()`](Self::resolve_import) for
    /// general import resolution.
    pub fn resolve_import_types_only(&self, specifier: &str) -> Option<String> {
        self.imports
            .as_ref()
            .and_then(|e| resolve_imports_types_only(e, specifier))
    }

    /// Returns `true` if `name` appears in `dependencies` or
    /// `devDependencies` with a `workspace:` protocol prefix.
    pub fn is_workspace_dep(&self, name: &str) -> bool {
        let is_ws = |v: &str| v.starts_with("workspace:");
        self.dependencies.get(name).is_some_and(|v| is_ws(v))
            || self.dev_dependencies.get(name).is_some_and(|v| is_ws(v))
    }
}

/// Conditions checked (in priority order) when resolving conditional exports
/// and imports. Covers the full set of standard Node.js conditions:
/// `types` (TypeScript), `import` (ESM), `module-sync`, `node`,
/// `default` (fallback), and `require` (CJS).
const CONDITION_PRIORITY: &[&str] = &[
    "types",
    "import",
    "module-sync",
    "node",
    "default",
    "require",
];

/// Resolves an [`ExportsField`] to a string value for the given `subpath`.
///
/// - `String`: matches only if `subpath == "."`.
/// - `Map`: looks up `subpath` as an exact key first, then falls back to
///   wildcard pattern keys (sorted longest-first for specificity). A map
///   that has only condition keys (no key starts with `.`) describes the
///   root entry.
/// - `Array`: tries each entry in order, returning the first match.
fn resolve_exports_value(field: &ExportsField, subpath: &str) -> Option<String> {
    match field {
        ExportsField::String(s) if subpath == "." => Some(s.clone()),
        ExportsField::String(_) => None,
        ExportsField::Null => None,
        ExportsField::Map(map) => {
            // Exact key lookup first.
            if let Some(entry) = map.get(subpath) {
                return resolve_to_string(entry);
            }
            if subpath == "." && !map.is_empty() && map.keys().all(|key| !key.starts_with('.')) {
                return resolve_to_string(field);
            }
            // Wildcard pattern fallback, longest pattern key wins.
            // A null entry for a matching pattern blocks resolution (returns None).
            let mut patterns: Vec<&String> = map.keys().filter(|k| k.contains('*')).collect();
            patterns.sort_by_key(|k| std::cmp::Reverse(k.len()));
            for pattern_key in patterns {
                if let Some(matched) = match_exports_pattern(pattern_key, subpath) {
                    if let Some(entry) = map.get(pattern_key.as_str()) {
                        if matches!(entry, ExportsField::Null) {
                            return None;
                        }
                        if let Some(value) = resolve_to_string(entry) {
                            return Some(substitute_pattern(&value, matched));
                        }
                    }
                }
            }
            None
        }
        ExportsField::Array(arr) => arr.iter().find_map(|e| resolve_exports_value(e, subpath)),
    }
}

/// Extracts a string from an [`ExportsField`], resolving conditional maps
/// by checking [`CONDITION_PRIORITY`] in order.
fn resolve_to_string(field: &ExportsField) -> Option<String> {
    match field {
        ExportsField::String(s) => Some(s.clone()),
        ExportsField::Null => None,
        ExportsField::Map(map) => {
            for cond in CONDITION_PRIORITY {
                if let Some(entry) = map.get(*cond) {
                    if let Some(s) = resolve_to_string(entry) {
                        return Some(s);
                    }
                }
            }
            None
        }
        ExportsField::Array(arr) => arr.iter().find_map(resolve_to_string),
    }
}

/// Resolves an [`ExportsField`] to a string value, looking only at the `"types"`
/// condition (including nested `"import"` / `"require"` / `"default"` branches).
///
/// Used by [`PackageJson::source_entry_point()`] and [`PackageJson::resolve_export_types_only()`]
/// to extract source entry points from conditional exports without falling back
/// to `"import"` or `"default"` for the final resolved value.
fn resolve_exports_types_only(field: &ExportsField, subpath: &str) -> Option<String> {
    match field {
        ExportsField::String(_) | ExportsField::Null => None,
        ExportsField::Map(map) => {
            // Exact key lookup first.
            if let Some(entry) = map.get(subpath) {
                return resolve_types_condition(entry);
            }
            // Wildcard pattern fallback, longest pattern key wins.
            let mut patterns: Vec<&String> = map.keys().filter(|k| k.contains('*')).collect();
            patterns.sort_by_key(|k| std::cmp::Reverse(k.len()));
            for pattern_key in patterns {
                if let Some(matched) = match_exports_pattern(pattern_key, subpath) {
                    if let Some(entry) = map.get(pattern_key.as_str()) {
                        if let Some(value) = resolve_types_condition(entry) {
                            return Some(substitute_pattern(&value, matched));
                        }
                    }
                }
            }
            None
        }
        ExportsField::Array(arr) => arr
            .iter()
            .find_map(|e| resolve_exports_types_only(e, subpath)),
    }
}

/// Resolves an [`ExportsField`] to a string value for the given `specifier`
/// in the `imports` field context.
///
/// Delegates to [`resolve_exports_value`] since the Map-level resolution logic
/// (exact key lookup + wildcard patterns) is identical for imports and exports.
/// In practice, `imports` fields are always Maps keyed by `#`-prefixed
/// specifiers, so the `String`-variant `"."` guard in `resolve_exports_value`
/// is never reached.
fn resolve_imports_value(field: &ExportsField, specifier: &str) -> Option<String> {
    resolve_exports_value(field, specifier)
}

/// Resolves an [`ExportsField`] to a string value in the `imports` field
/// context, looking only at the `"types"` condition (including nested
/// `"import"` / `"require"` / `"default"` branches).
///
/// Delegates to [`resolve_exports_types_only`] since the resolution logic
/// is identical — only the calling context differs (imports vs exports).
fn resolve_imports_types_only(field: &ExportsField, specifier: &str) -> Option<String> {
    resolve_exports_types_only(field, specifier)
}

/// Extracts a string from the `"types"` condition, descending into
/// `"import"`, `"require"`, and `"default"` branches to find nested
/// `"types"` conditions.
///
/// Resolution order:
/// 1. Direct `"types"` key at the current level
/// 2. `"import"` branch -> recursive `resolve_types_condition`
/// 3. `"require"` branch -> recursive `resolve_types_condition`
/// 4. `"default"` branch -> recursive `resolve_types_condition`
fn resolve_types_condition(field: &ExportsField) -> Option<String> {
    match field {
        ExportsField::String(_) | ExportsField::Null => None,
        ExportsField::Map(map) => {
            // 1. Direct "types" condition at this level
            if let Some(entry) = map.get("types") {
                if let Some(s) = resolve_to_string(entry) {
                    return Some(s);
                }
            }
            // 2. Descend into "import", "require", "default" branches
            for condition in &["import", "require", "default"] {
                if let Some(entry) = map.get(*condition) {
                    if let Some(s) = resolve_types_condition(entry) {
                        return Some(s);
                    }
                }
            }
            None
        }
        ExportsField::Array(arr) => arr.iter().find_map(resolve_types_condition),
    }
}

/// Matches a wildcard `pattern_key` (containing exactly one `*`) against `subpath`.
///
/// Returns the slice of `subpath` that corresponds to the `*` wildcard on success,
/// or `None` if the pattern does not match.
fn match_exports_pattern<'a>(pattern_key: &str, subpath: &'a str) -> Option<&'a str> {
    let star = pattern_key.find('*')?;
    let prefix = &pattern_key[..star];
    let suffix = &pattern_key[star + 1..];
    let rest = subpath.strip_prefix(prefix)?;
    if suffix.is_empty() {
        Some(rest)
    } else {
        rest.strip_suffix(suffix)
    }
}

/// Substitutes the `*` wildcard in `value` with `matched`.
///
/// Used after [`match_exports_pattern`] to produce the final resolved path.
fn substitute_pattern(value: &str, matched: &str) -> String {
    value.replacen('*', matched, 1)
}

/// Recursively converts a `serde_json::Value` into an [`ExportsField`].
fn parse_exports_field(value: &serde_json::Value) -> ExportsField {
    match value {
        serde_json::Value::String(s) => ExportsField::String(s.clone()),
        serde_json::Value::Object(map) => {
            let entries = entries_in_specified_file_order(map)
                .map(|(k, v)| (k.clone(), parse_exports_field(v)))
                .collect();
            ExportsField::Map(entries)
        }
        serde_json::Value::Array(arr) => {
            let items = arr.iter().map(parse_exports_field).collect();
            ExportsField::Array(items)
        }
        serde_json::Value::Null => ExportsField::Null,
        _ => ExportsField::String(String::new()),
    }
}

/// Extracts a `HashMap<String, String>` from a JSON object value.
///
/// Returns an empty map if the value is `None` or not an object.
fn parse_string_map(value: Option<&serde_json::Value>) -> HashMap<String, String> {
    value
        .and_then(|v| v.as_object())
        .map(|obj| {
            sorted_entries(obj)
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pkg(exports: ExportsField) -> PackageJson {
        PackageJson {
            name: None,
            main: None,
            types: None,
            exports: Some(exports),
            imports: None,
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        }
    }

    // --- resolve_exports_value: String variant subpath guard ---

    #[test]
    fn string_exports_root_subpath_resolves() {
        let pkg = make_pkg(ExportsField::String("./dist/index.js".to_string()));
        assert_eq!(pkg.resolve_export("."), Some("./dist/index.js".to_string()));
    }

    #[test]
    fn string_exports_non_root_subpath_returns_none() {
        // Exercises the `subpath == "."` guard: a non-"." subpath must NOT match
        // a bare String exports value. Kills the mutant that makes the guard always true.
        let pkg = make_pkg(ExportsField::String("./dist/index.js".to_string()));
        assert_eq!(pkg.resolve_export("./utils"), None);
        assert_eq!(pkg.resolve_export("./foo/bar"), None);
    }

    #[test]
    fn map_exports_exact_subpath_resolves() {
        let mut map = HashMap::new();
        map.insert(
            "./utils".to_string(),
            ExportsField::String("./dist/utils.js".to_string()),
        );
        let pkg = make_pkg(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("./utils"),
            Some("./dist/utils.js".to_string())
        );
    }

    #[test]
    fn map_exports_unknown_subpath_returns_none() {
        let mut map = HashMap::new();
        map.insert(
            ".".to_string(),
            ExportsField::String("./dist/index.js".to_string()),
        );
        let pkg = make_pkg(ExportsField::Map(map));
        assert_eq!(pkg.resolve_export("./unknown"), None);
    }

    #[test]
    fn wildcard_exports_pattern_resolves_with_substitution() {
        let mut map = HashMap::new();
        map.insert(
            "./features/*".to_string(),
            ExportsField::String("./dist/features/*.js".to_string()),
        );
        let pkg = make_pkg(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("./features/auth"),
            Some("./dist/features/auth.js".to_string())
        );
    }
}
