//! EnrichmentReducer that computes nextest filter expressions for Rust test files.
//!
//! For each `.rs` graph node with a test signal from [`RustTestDetector`] and for
//! each root file of a Cargo test target, this reducer derives the Rust module
//! path from the file's root-relative path and writes a `rust.nextest_filter`
//! annotation containing the nextest filter expression.
//!
//! This enables downstream consumers (NAPI adapters, CI tooling) to build
//! precise `cargo nextest run -E '<filter>'` commands that scope test execution
//! to only the modules affected by a change.
//!
//! [`RustTestDetector`]: soll_facts::custom::rust_test::RustTestDetector

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use soll_core::path::normalize_path;
use soll_core::{AnnotationKey, FileId, TypeTag, Vfs};
use soll_discovery::cargo::{canonical_dir, cargo_filter_member_dirs};
use soll_facts::custom::rust_test::{
    RUST_ITEM_MACRO_CALLS, RUST_MACRO_TEST_COUNT, RUST_OVERSIZED, RUST_TEST_MACRO_DEFS,
};
use soll_facts::types::FileFact;
use soll_resolver::cargo_targets::{
    cargo_targets, package_dir_of, package_name, CargoTarget, TargetKind,
};

use crate::reducer::builtins::rust::RUST_PATH_OVERRIDE;
use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// Typed annotation key for the nextest filter expression.
///
/// The value is a `String` containing a nextest filter expression fragment,
/// e.g. `"package(soll-parser) & test(/^rust::/)"`. Consumers combine
/// multiple fragments with `|` to build a complete `-E` expression.
pub const NEXTEST_FILTER: AnnotationKey<String> =
    AnnotationKey::new("rust.nextest_filter", TypeTag::String);

/// Typed annotation key for the derived module path within the crate.
///
/// The value is a `String`, e.g. `"reducer::builtins::rust"` for the file
/// `crates/graph/src/reducer/builtins/rust.rs`. Empty string for root modules
/// (`lib.rs`, `main.rs`).
pub const MODULE_PATH: AnnotationKey<String> =
    AnnotationKey::new("rust.module_path", TypeTag::String);

/// Typed annotation key for `rust.has_test_module` (set by `RustTestDetector` in facts).
///
/// Defined locally because the facts crate has not yet exported typed keys.
/// The key name and tag must match the facts crate's definition exactly.
const RUST_HAS_TEST_MODULE: AnnotationKey<bool> =
    AnnotationKey::new("rust.has_test_module", TypeTag::Bool);

/// Typed annotation key for `rust.test_fn_count` (set by `RustTestDetector` in facts).
///
/// Defined locally because the facts crate has not yet exported typed keys.
/// The key name and tag must match the facts crate's definition exactly.
const RUST_TEST_FN_COUNT: AnnotationKey<u32> =
    AnnotationKey::new("rust.test_fn_count", TypeTag::U32);

/// Enrichment reducer that annotates Rust test files with nextest filter
/// expressions derived from their module path and owning crate.
///
/// A file whose nearest package is not a member of the Cargo workspace at the
/// root gets no filter, because cargo-nextest rejects a filter that names a
/// package outside the workspace. A repository without a root `Cargo.toml`
/// has no workspace to check, and every nearest package is named.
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
    ///   `test()` filter scoped to that module. A file has tests when the detector
    ///   saw a test module, a `#[test]` function, a `#[test]` inside a macro, or an
    ///   item-level call of a macro that another file defines with a `#[test]`.
    ///   A file that defines such a macro, and another file invokes it, gets the
    ///   whole-package filter, because a textual macro scope has no import edge to
    ///   the files that invoke the macro. A file above the parse limit also gets the
    ///   whole-package filter, because the detector did not read it.
    /// - **Integration tests** (the root file of a Cargo test target): takes the
    ///   binary name from [`cargo_targets`] and builds a `binary()` filter
    ///   targeting that test binary. The filter does not depend on the detector,
    ///   because the tests of a target can come from a macro or sit in a file
    ///   that is too large to parse.
    /// - **Bench and example targets** (the root file of a `benches/` or `examples/`
    ///   target): when the file has a test signal, builds a whole-package filter,
    ///   because `cargo nextest run --all-targets` runs the tests of these targets
    ///   and the binary name of such a target is not derived here. A helper module
    ///   that only a test target imports has no filter of its own: the filter of
    ///   the importing target applies.
    /// - **Binary targets outside `src/main.rs`** (for example `src/bin/tool.rs`): the
    ///   root file gets a `binary()` filter, because its module path starts at the
    ///   binary and not at `src/`. A module below the folder of such a binary gets the
    ///   whole-package filter.
    /// - **Modules with a `#[path]` attribute**: a source file that gets another module
    ///   name from its declaration gets the whole-package filter, because its path does
    ///   not give the names of its tests.
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        let target_cache: RefCell<HashMap<PathBuf, Vec<CargoTarget>>> =
            RefCell::new(HashMap::new());
        let package_dir_cache: RefCell<HashMap<PathBuf, Option<PathBuf>>> =
            RefCell::new(HashMap::new());
        let all_facts: Vec<&FileFact> = ctx.facts.iter().map(|(_, fact)| fact).collect();
        let test_macros = TestMacros::collect(&all_facts);
        let renamed_modules = renamed_modules(ctx.root, &all_facts);
        let member_dirs: Option<HashSet<PathBuf>> = cargo_filter_member_dirs(ctx.root, ctx.vfs)
            .map(|dirs| {
                dirs.into_iter()
                    .flat_map(|dir| [canonical_dir(&dir), dir])
                    .collect()
            });
        let entries: Vec<(FileId, String, Option<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let path = fact.path.as_str();
                if !path.ends_with(".rs") {
                    return None;
                }

                let file = ctx.root.join(path);
                let package_dir = file.parent().and_then(|parent| {
                    package_dir_cache
                        .borrow_mut()
                        .entry(parent.to_path_buf())
                        .or_insert_with(|| package_dir_of(&file, ctx.root, ctx.vfs))
                        .clone()
                });
                let package_dir = package_dir.filter(|dir| {
                    member_dirs.as_ref().is_none_or(|members| {
                        members.contains(&normalize_path(dir))
                            || members.contains(&canonical_dir(dir))
                    })
                });
                let (binary, harness_root, own_binary) = package_dir
                    .as_ref()
                    .map(|dir| {
                        let mut cache = target_cache.borrow_mut();
                        let targets = cache
                            .entry(dir.clone())
                            .or_insert_with(|| cargo_targets(dir, ctx.vfs));
                        (
                            test_target_name(targets, &file),
                            is_bench_or_example_root(targets, &file),
                            own_binary_of(targets, dir, &file),
                        )
                    })
                    .unwrap_or((None, false, None));
                if binary.is_none() && !has_test_signal(fact, &test_macros) {
                    return None;
                }

                let package =
                    package_dir.and_then(|dir| package_name(&dir, ctx.vfs).map(|name| (dir, name)));

                if let Some(binary) = binary {
                    let filter = package
                        .as_ref()
                        .map(|(_, pkg)| format!("package({pkg}) & binary({binary})"));
                    Some((fact.file_id, String::new(), filter))
                } else if harness_root {
                    let filter = package.as_ref().map(|(_, pkg)| format!("package({pkg})"));
                    Some((fact.file_id, String::new(), filter))
                } else if let Some(own_binary) = own_binary {
                    let filter = package.as_ref().map(|(_, pkg)| match own_binary {
                        OwnBinary::Root(name) => format!("package({pkg}) & binary({name})"),
                        OwnBinary::Module => format!("package({pkg})"),
                    });
                    Some((fact.file_id, String::new(), filter))
                } else if let Some(module_path) = derive_module_path(path) {
                    let filter = package.as_ref().map(|(_, pkg)| {
                        if module_path.is_empty()
                            || is_oversized(fact)
                            || renamed_modules.iter().any(|path| file.starts_with(path))
                            || test_macros.defined_in_use_elsewhere(fact)
                        {
                            format!("package({pkg})")
                        } else {
                            format!("package({pkg}) & test(/^{module_path}::/)")
                        }
                    });
                    Some((fact.file_id, module_path, filter))
                } else {
                    None
                }
            })
            .collect();

        for (file_id, module_path, filter) in entries {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.annotations.set(&MODULE_PATH, &module_path);

                if let Some(f) = &filter {
                    node.annotations.set(&NEXTEST_FILTER, f);
                }
            }
        }
    }
}

/// The source files that a `#[path]` attribute of another source file loads under a module
/// name that differs from the name that the path of the file gives, and the folders of these
/// files. A child module of such a file is in its folder and gets the other name too. The folder
/// of the declaring file is not in the set, because it holds unrelated modules.
fn renamed_modules(root: &Path, facts: &[&FileFact]) -> HashSet<PathBuf> {
    let mut renamed = HashSet::new();
    for fact in facts {
        let Some(overrides) = fact.annotations.get(&RUST_PATH_OVERRIDE) else {
            continue;
        };
        let Some(parent) = derive_module_path(fact.path.as_str()) else {
            continue;
        };
        let declaring = root.join(fact.path.as_str());
        let Some(folder) = declaring.parent() else {
            continue;
        };
        for (name, paths) in &overrides {
            let declared = if parent.is_empty() {
                name.clone()
            } else {
                format!("{parent}::{name}")
            };
            for path in paths.iter().filter(|path| !path.is_empty()) {
                let file = normalize_path(&folder.join(path));
                let derived = file
                    .strip_prefix(root)
                    .ok()
                    .and_then(Path::to_str)
                    .and_then(derive_module_path);
                if derived.is_some_and(|derived| derived != declared) {
                    renamed.extend(
                        file.parent()
                            .filter(|parent| !declaring.starts_with(parent))
                            .map(Path::to_path_buf),
                    );
                    renamed.insert(file);
                }
            }
        }
    }
    renamed
}

struct TestMacros {
    defined: HashSet<String>,
    foreign_callers: HashSet<String>,
}

impl TestMacros {
    fn collect(facts: &[&FileFact]) -> Self {
        let defined: HashSet<String> = facts
            .iter()
            .filter_map(|fact| fact.annotations.get(&RUST_TEST_MACRO_DEFS))
            .flatten()
            .collect();
        let mut foreign_callers: HashSet<String> = HashSet::new();
        for fact in facts {
            let own_defs = fact
                .annotations
                .get(&RUST_TEST_MACRO_DEFS)
                .unwrap_or_default();
            foreign_callers.extend(
                fact.annotations
                    .get(&RUST_ITEM_MACRO_CALLS)
                    .into_iter()
                    .flatten()
                    .filter(|call| defined.contains(call) && !own_defs.contains(call)),
            );
        }
        Self {
            defined,
            foreign_callers,
        }
    }

    fn is_defined(&self, name: &str) -> bool {
        self.defined.contains(name)
    }

    fn defined_in_use_elsewhere(&self, fact: &FileFact) -> bool {
        fact.annotations
            .get(&RUST_TEST_MACRO_DEFS)
            .into_iter()
            .flatten()
            .any(|name| self.foreign_callers.contains(&name))
    }
}

fn is_oversized(fact: &FileFact) -> bool {
    fact.annotations.get(&RUST_OVERSIZED).unwrap_or(false)
}

fn has_test_signal(fact: &FileFact, test_macros: &TestMacros) -> bool {
    let has_module: bool = fact.annotations.get(&RUST_HAS_TEST_MODULE).unwrap_or(false);
    let test_count: u32 = fact.annotations.get(&RUST_TEST_FN_COUNT).unwrap_or(0);
    let macro_test_count: u32 = fact.annotations.get(&RUST_MACRO_TEST_COUNT).unwrap_or(0);
    has_module
        || is_oversized(fact)
        || test_count > 0
        || macro_test_count > 0
        || fact
            .annotations
            .get(&RUST_ITEM_MACRO_CALLS)
            .is_some_and(|calls| calls.iter().any(|call| test_macros.is_defined(call)))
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
    } else {
        root_relative_path.strip_prefix("src/")?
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
/// The name comes from the Cargo test targets of the owning package (see
/// [`cargo_targets`]): `tests/<stem>.rs`, `tests/<name>/main.rs` and
/// `[[test]]` entries with their own `path`. Returns `None` when the file is
/// not the root of a test target, for example a helper module in `tests/`.
///
/// # Examples
///
/// - `crates/foo/tests/bar_tests.rs` → `Some("bar_tests")`
/// - `crates/foo/tests/bar/main.rs` → `Some("bar")`
/// - `crates/foo/tests/nested/helper.rs` → `None` (helper module)
/// - `crates/foo/src/lib.rs` → `None` (not a test target)
pub fn derive_integration_test_binary(
    root: &Path,
    root_relative_path: &str,
    vfs: &dyn Vfs,
) -> Option<String> {
    let file = root.join(root_relative_path);
    let package_dir = package_dir_of(&file, root, vfs)?;
    test_target_name(&cargo_targets(&package_dir, vfs), &file)
}

fn is_bench_or_example_root(targets: &[CargoTarget], file: &Path) -> bool {
    targets
        .iter()
        .any(|t| matches!(t.kind, TargetKind::Bench | TargetKind::Example) && t.root == file)
}

enum OwnBinary {
    Root(String),
    Module,
}

fn own_binary_of(targets: &[CargoTarget], package_dir: &Path, file: &Path) -> Option<OwnBinary> {
    let sources = package_dir.join("src");
    let main = sources.join("main.rs");
    let mut binaries = targets
        .iter()
        .filter(|t| t.kind == TargetKind::Bin && t.root != main);
    if let Some(root) = binaries.clone().find(|t| t.root == file) {
        return Some(OwnBinary::Root(root.name.clone()));
    }
    binaries
        .any(|t| {
            t.root
                .parent()
                .is_some_and(|folder| folder != sources && file.starts_with(folder))
        })
        .then_some(OwnBinary::Module)
}

fn test_target_name(targets: &[CargoTarget], file: &Path) -> Option<String> {
    targets
        .iter()
        .find(|t| t.kind == TargetKind::Test && t.root == file)
        .map(|t| t.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::MemoryFs;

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

    fn binary(files: &[&str], manifest_dir: &str, manifest: &str, path: &str) -> Option<String> {
        let mut vfs = MemoryFs::new();
        vfs.add_file(&format!("/ws/{manifest_dir}/Cargo.toml"), manifest);
        for file in files {
            vfs.add_file(&format!("/ws/{file}"), "");
        }
        derive_integration_test_binary(Path::new("/ws"), path, &vfs)
    }

    const PKG: &str = "[package]\nname = \"foo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    #[test]
    fn integration_binary_crate_test_file() {
        assert_eq!(
            binary(
                &["crates/foo/tests/bar_tests.rs"],
                "crates/foo",
                PKG,
                "crates/foo/tests/bar_tests.rs"
            ),
            Some("bar_tests".to_string())
        );
    }

    #[test]
    fn integration_binary_nested_helper_returns_none() {
        assert_eq!(
            binary(
                &["crates/foo/tests/nested/helper.rs"],
                "crates/foo",
                PKG,
                "crates/foo/tests/nested/helper.rs"
            ),
            None
        );
    }

    #[test]
    fn integration_binary_crate_directory_target_main() {
        assert_eq!(
            binary(
                &["crates/foo/tests/bar/main.rs"],
                "crates/foo",
                PKG,
                "crates/foo/tests/bar/main.rs"
            ),
            Some("bar".to_string())
        );
    }

    #[test]
    fn integration_binary_top_level_directory_target_main() {
        assert_eq!(
            binary(&["tests/bar/main.rs"], "", PKG, "tests/bar/main.rs"),
            Some("bar".to_string())
        );
    }

    #[test]
    fn integration_binary_directory_target_helper_returns_none() {
        assert_eq!(
            binary(
                &[
                    "crates/foo/tests/bar/main.rs",
                    "crates/foo/tests/bar/helper.rs"
                ],
                "crates/foo",
                PKG,
                "crates/foo/tests/bar/helper.rs"
            ),
            None
        );
    }

    #[test]
    fn integration_binary_top_level_test() {
        assert_eq!(
            binary(&["tests/integration.rs"], "", PKG, "tests/integration.rs"),
            Some("integration".to_string())
        );
    }

    #[test]
    fn integration_binary_src_file_returns_none() {
        assert_eq!(
            binary(
                &["crates/foo/src/lib.rs"],
                "crates/foo",
                PKG,
                "crates/foo/src/lib.rs"
            ),
            None
        );
    }

    #[test]
    fn integration_binary_declared_test_path_uses_declared_name() {
        let manifest = format!("{PKG}\n[[test]]\nname = \"x\"\npath = \"it/x.rs\"\n");
        assert_eq!(
            binary(
                &["crates/foo/it/x.rs"],
                "crates/foo",
                &manifest,
                "crates/foo/it/x.rs"
            ),
            Some("x".to_string())
        );
    }

    #[test]
    fn integration_binary_autotests_false_hides_inferred_test() {
        let manifest = format!("{PKG}autotests = false\n");
        assert_eq!(
            binary(
                &["crates/foo/tests/bar.rs"],
                "crates/foo",
                &manifest,
                "crates/foo/tests/bar.rs"
            ),
            None
        );
    }

    #[test]
    fn integration_binary_renamed_test_target_uses_declared_name() {
        let manifest = format!("{PKG}\n[[test]]\nname = \"renamed\"\npath = \"tests/bar.rs\"\n");
        assert_eq!(
            binary(
                &["crates/foo/tests/bar.rs"],
                "crates/foo",
                &manifest,
                "crates/foo/tests/bar.rs"
            ),
            Some("renamed".to_string())
        );
    }
}
