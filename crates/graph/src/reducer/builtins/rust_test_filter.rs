//! EnrichmentReducer that computes nextest filter expressions for Rust test files.
//!
//! For each `.rs` graph node annotated with `rust.has_test_module = true` (set
//! by [`RustTestDetector`]), this reducer derives the Rust module path from the
//! file's root-relative path and writes a `rust.nextest_filter` annotation
//! containing the nextest filter expression.
//!
//! This enables downstream consumers (NAPI adapters, CI tooling) to build
//! precise `cargo nextest run -E '<filter>'` commands that scope test execution
//! to only the modules affected by a change.
//!
//! [`RustTestDetector`]: soll_facts::custom::rust_test::RustTestDetector

use soll_core::FileId;

use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// Annotation key for the nextest filter expression.
///
/// The value is a `String` containing a nextest filter expression fragment,
/// e.g. `"package(soll-parser) & test(/^rust::/)"`. Consumers combine
/// multiple fragments with `|` to build a complete `-E` expression.
pub const NEXTEST_FILTER_KEY: &str = "rust.nextest_filter";

/// Annotation key for the derived module path within the crate.
///
/// The value is a `String`, e.g. `"reducer::builtins::rust"` for the file
/// `crates/graph/src/reducer/builtins/rust.rs`. Empty string for root modules
/// (`lib.rs`, `main.rs`).
pub const MODULE_PATH_KEY: &str = "rust.module_path";

/// Enrichment reducer that annotates Rust test files with nextest filter
/// expressions derived from their module path and owning crate.
///
/// Requires [`RustTestDetector`] to have run first (reads `rust.has_test_module`
/// annotation). Requires workspace topology to include Cargo workspace packages
/// for crate-to-package-name resolution.
#[derive(Debug)]
pub struct RustTestFilterEnricher;

impl RustTestFilterEnricher {
    /// Creates a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustTestFilterEnricher {
    fn default() -> Self {
        Self::new()
    }
}

impl EnrichmentReducer for RustTestFilterEnricher {
    fn name(&self) -> &str {
        "RustTestFilter"
    }

    /// Scans all `.rs` graph nodes for test annotations and writes nextest
    /// filter expressions on nodes that have tests.
    ///
    /// Handles two kinds of test files:
    /// - **Source modules** (`src/**/*.rs`): derives a module path and builds a
    ///   `test()` filter scoped to that module.
    /// - **Integration tests** (`tests/*.rs`): derives the binary name and builds
    ///   a `binary()` filter targeting that test binary.
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        // Collect (file_id, module_path, filter) tuples from facts,
        // then write annotations in a second pass to avoid borrow conflicts.
        let entries: Vec<(FileId, String, Option<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let path = fact.path.as_str();
                if !path.ends_with(".rs") {
                    return None;
                }

                let has_tests: bool = fact
                    .annotations
                    .get("rust.has_test_module")
                    .unwrap_or(false);
                let test_count: u32 = fact.annotations.get("rust.test_fn_count").unwrap_or(0);
                if !has_tests && test_count == 0 {
                    return None;
                }

                if let Some(module_path) = derive_module_path(path) {
                    let filter = find_package_name(path, ctx).map(|pkg| {
                        if module_path.is_empty() {
                            format!("package({pkg})")
                        } else {
                            format!("package({pkg}) & test(/^{module_path}::/)")
                        }
                    });
                    Some((fact.file_id, module_path, filter))
                } else if let Some(binary) = derive_integration_test_binary(path) {
                    let filter = find_package_name(path, ctx)
                        .map(|pkg| format!("package({pkg}) & binary({binary})"));
                    Some((fact.file_id, String::new(), filter))
                } else {
                    None
                }
            })
            .collect();

        for (file_id, module_path, filter) in entries {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.annotations.set_json(MODULE_PATH_KEY, &module_path);

                if let Some(f) = &filter {
                    node.annotations.set_json(NEXTEST_FILTER_KEY, f);
                }
            }
        }
    }
}

/// Derives the Rust module path from a root-relative file path.
///
/// Finds the `src/` segment, strips it, removes the `.rs` extension, and
/// handles special cases (`lib.rs`, `main.rs`, `mod.rs`). Returns `None`
/// if the path doesn't contain a `src/` segment.
///
/// # Examples
///
/// - `crates/parser/src/rust.rs` → `Some("rust")`
/// - `crates/core/src/lib.rs` → `Some("")` (root module)
/// - `crates/graph/src/reducer/builtins/rust.rs` → `Some("reducer::builtins::rust")`
/// - `crates/parser/src/utils/mod.rs` → `Some("utils")`
pub fn derive_module_path(root_relative_path: &str) -> Option<String> {
    // Handle both "crates/foo/src/bar.rs" and "src/bar.rs" (top-level crate).
    let after_src = if let Some(idx) = root_relative_path.find("/src/") {
        &root_relative_path[idx + "/src/".len()..]
    } else if let Some(rest) = root_relative_path.strip_prefix("src/") {
        rest
    } else {
        return None;
    };

    let without_ext = after_src.strip_suffix(".rs")?;

    // lib.rs and main.rs are root modules.
    if without_ext == "lib" || without_ext == "main" {
        return Some(String::new());
    }

    // mod.rs: use the parent directory path.
    if let Some(parent) = without_ext.strip_suffix("/mod") {
        return Some(parent.replace('/', "::"));
    }
    if without_ext == "mod" {
        // src/mod.rs — unusual but possible, treat as root.
        return Some(String::new());
    }

    Some(without_ext.replace('/', "::"))
}

/// Derives the nextest test binary name for an integration test file.
///
/// Returns `Some(stem)` for paths matching `crates/*/tests/<stem>.rs`
/// or `tests/<stem>.rs` (top-level). Returns `None` for non-test paths
/// or paths in `tests/` subdirectories (helper modules).
///
/// # Examples
///
/// - `crates/foo/tests/bar_tests.rs` → `Some("bar_tests")`
/// - `crates/foo/tests/nested/helper.rs` → `None` (subdirectory helper)
/// - `tests/integration.rs` → `Some("integration")` (top-level)
/// - `crates/foo/src/lib.rs` → `None` (not a test file)
pub fn derive_integration_test_binary(root_relative_path: &str) -> Option<String> {
    let parts: Vec<&str> = root_relative_path.split('/').collect();

    match parts.as_slice() {
        // crates/<name>/tests/<stem>.rs — direct child only
        [_, _, "tests", file] if file.ends_with(".rs") => {
            Some(file.strip_suffix(".rs").unwrap().to_owned())
        }
        // tests/<stem>.rs — top-level crate integration test
        ["tests", file] if file.ends_with(".rs") => {
            Some(file.strip_suffix(".rs").unwrap().to_owned())
        }
        _ => None,
    }
}

/// Finds the Cargo package name for a file by reading the `Cargo.toml` in
/// its crate directory.
///
/// Extracts the `crates/<name>/` prefix from the path, joins it with the
/// workspace root from the reducer context, and reads the Cargo.toml.
fn find_package_name(root_relative_path: &str, ctx: &ReducerContext<'_>) -> Option<String> {
    let parts: Vec<&str> = root_relative_path.split('/').collect();
    if parts.len() < 3 || parts[0] != "crates" {
        return None;
    }
    let crate_dir = ctx.root.join("crates").join(parts[1]);
    let cargo_toml = crate_dir.join("Cargo.toml");
    let content = ctx.vfs.read_to_string(&cargo_toml).ok()?;

    #[derive(serde::Deserialize)]
    struct CargoToml {
        package: Option<Package>,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
    }

    let parsed: CargoToml = toml::from_str(&content).ok()?;
    parsed.package.map(|p| p.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_path_regular_file() {
        assert_eq!(
            derive_module_path("crates/parser/src/rust.rs"),
            Some("rust".to_string())
        );
    }

    #[test]
    fn module_path_lib_rs() {
        assert_eq!(
            derive_module_path("crates/core/src/lib.rs"),
            Some(String::new())
        );
    }

    #[test]
    fn module_path_main_rs() {
        assert_eq!(
            derive_module_path("crates/cli/src/main.rs"),
            Some(String::new())
        );
    }

    #[test]
    fn module_path_nested() {
        assert_eq!(
            derive_module_path("crates/graph/src/reducer/builtins/rust.rs"),
            Some("reducer::builtins::rust".to_string())
        );
    }

    #[test]
    fn module_path_mod_rs() {
        assert_eq!(
            derive_module_path("crates/parser/src/utils/mod.rs"),
            Some("utils".to_string())
        );
    }

    #[test]
    fn module_path_no_src_segment() {
        assert_eq!(derive_module_path("tests/integration.rs"), None);
    }

    #[test]
    fn module_path_top_level_src() {
        assert_eq!(
            derive_module_path("src/config.rs"),
            Some("config".to_string())
        );
    }

    #[test]
    fn integration_binary_crate_test_file() {
        assert_eq!(
            derive_integration_test_binary("crates/foo/tests/bar_tests.rs"),
            Some("bar_tests".to_string())
        );
    }

    #[test]
    fn integration_binary_nested_helper_returns_none() {
        assert_eq!(
            derive_integration_test_binary("crates/foo/tests/nested/helper.rs"),
            None
        );
    }

    #[test]
    fn integration_binary_top_level_test() {
        assert_eq!(
            derive_integration_test_binary("tests/integration.rs"),
            Some("integration".to_string())
        );
    }

    #[test]
    fn integration_binary_src_file_returns_none() {
        assert_eq!(
            derive_integration_test_binary("crates/foo/src/lib.rs"),
            None
        );
    }
}
