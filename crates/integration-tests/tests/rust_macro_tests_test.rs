use std::fs;
use std::path::{Path, PathBuf};

use integration_tests::suite::plugin_pipeline_builder;
use soll_core::vfs::OsFs;
use soll_core::{FileId, WorkspaceDiscovery};
use soll_discovery::CargoWorkspaceDiscovery;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::PipelineInput;
use soll_graph::reducer::builtins::rust_test_filter::NEXTEST_FILTER;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;
use tempfile::TempDir;

const LOCAL_MACRO: &str = "macro_rules! gen {\n    ($name:ident) => {\n        #[test]\n        fn $name() {}\n    };\n}\n\ngen!(first);\ngen!(second);\n";
const REPETITION_MACRO: &str = "macro_rules! gen_all {\n    ($($name:ident),*) => {\n        $(\n            #[test]\n            fn $name() {}\n        )*\n    };\n}\n\ngen_all!(first, second);\n";
const PROPTEST: &str = "proptest::proptest! {\n    #[test]\n    fn bounded(x in 0..5u8) {\n        assert!(x < 5);\n    }\n}\n";
const SHARED_MACRO: &str = "#[macro_export]\nmacro_rules! gen_tests {\n    ($name:ident) => {\n        #[test]\n        fn $name() {}\n    };\n}\n";
const INLINE_MODULE: &str = "pub fn run() {}\n\n#[cfg(test)]\nmod tests {\n    macro_rules! gen {\n        ($name:ident) => {\n            #[test]\n            fn $name() {}\n        };\n    }\n    gen!(inside);\n}\n";

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        root,
        "crates/alpha/src/lib.rs",
        "#[macro_use]\nmod macros;\nmod inline;\nmod plain;\nmod plain_macro;\nmod unit_local;\nmod unit_proptest;\nmod unit_shared;\nmod unit_repetition;\n",
    );
    write(root, "crates/alpha/src/macros.rs", SHARED_MACRO);
    write(root, "crates/alpha/src/inline.rs", INLINE_MODULE);
    write(root, "crates/alpha/src/plain.rs", "pub fn plain() {}\n");
    write(
        root,
        "crates/alpha/src/plain_macro.rs",
        "macro_rules! twice {\n    ($e:expr) => {\n        $e + $e\n    };\n}\n\nthread_local! {\n    static VALUE: u8 = twice!(1);\n}\n",
    );
    for name in ["unit_local", "unit_proptest", "unit_shared"] {
        write(
            root,
            &format!("crates/alpha/src/{name}.rs"),
            "#[cfg(test)]\nmod tests;\n",
        );
    }
    write(
        root,
        "crates/alpha/src/unit_repetition.rs",
        "#[cfg(test)]\nmod tests;\n",
    );
    write(
        root,
        "crates/alpha/src/unit_repetition/tests.rs",
        REPETITION_MACRO,
    );
    write(root, "crates/alpha/src/unit_local/tests.rs", LOCAL_MACRO);
    write(root, "crates/alpha/src/unit_proptest/tests.rs", PROPTEST);
    write(
        root,
        "crates/alpha/src/unit_shared/tests.rs",
        "gen_tests!(shared_one);\n",
    );
    write(root, "crates/alpha/tests/local_macro.rs", LOCAL_MACRO);
    write(root, "crates/alpha/tests/proptest_target.rs", PROPTEST);
    write(
        root,
        "crates/alpha/tests/shared_macro.rs",
        "#[macro_use]\nmod common;\n\ngen_tests!(from_common);\n",
    );
    write(
        root,
        "crates/alpha/tests/common/mod.rs",
        &SHARED_MACRO.replace("#[macro_export]\n", ""),
    );
    write(
        root,
        "crates/alpha/tests/oversized.rs",
        &format!("#[test]\nfn runs() {{}}\n\n// {}\n", "x".repeat(110 * 1024)),
    );
    write(
        root,
        "crates/alpha/tests/no_visible_test.rs",
        "fn helper() {}\n",
    );
    dir
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn affected_filters(root: &Path, changed: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    collect(&root.join("crates"), &mut files);
    let topology = CargoWorkspaceDiscovery.discover(root, &OsFs).unwrap();
    let input = PipelineInput {
        files: &files,
        root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = plugin_pipeline_builder().build(&input, &mut ReducerCache::new());
    let changed_id = result
        .interner
        .lookup(changed)
        .map(FileId::new)
        .unwrap_or_else(|| panic!("{changed} not in the interner"));
    let affected = AffectedSet::compute(&[changed_id], &result.graph, SelectionTask::default());
    let mut out: Vec<(String, String)> = result
        .graph
        .nodes_by_path()
        .filter(|n| affected.is_affected(n.file_id))
        .filter_map(|n| {
            n.annotations
                .get(&NEXTEST_FILTER)
                .map(|f| (n.path.as_str().to_owned(), f))
        })
        .collect();
    out.sort();
    out
}

fn expect(changed: &str, filter: &str) -> Vec<(String, String)> {
    vec![(changed.to_owned(), filter.to_owned())]
}

#[test]
fn rust_macro_tests_target_with_local_macro_rules_gets_binary_filter() {
    let dir = fixture();
    let changed = "crates/alpha/tests/local_macro.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & binary(local_macro)")
    );
}

#[test]
fn rust_macro_tests_target_with_proptest_gets_binary_filter() {
    let dir = fixture();
    let changed = "crates/alpha/tests/proptest_target.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & binary(proptest_target)")
    );
}

#[test]
fn rust_macro_tests_change_of_shared_macro_file_selects_invoking_target() {
    let dir = fixture();
    assert_eq!(
        affected_filters(dir.path(), "crates/alpha/tests/common/mod.rs"),
        expect(
            "crates/alpha/tests/shared_macro.rs",
            "package(alpha-pkg) & binary(shared_macro)"
        )
    );
}

#[test]
fn rust_macro_tests_target_without_visible_test_is_kept() {
    let dir = fixture();
    let changed = "crates/alpha/tests/no_visible_test.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & binary(no_visible_test)")
    );
}

#[test]
fn rust_macro_tests_unit_module_with_local_macro_rules_gets_module_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/unit_local/tests.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & test(/^unit_local::tests::/)")
    );
}

#[test]
fn rust_macro_tests_unit_module_with_proptest_gets_module_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/unit_proptest/tests.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(
            changed,
            "package(alpha-pkg) & test(/^unit_proptest::tests::/)"
        )
    );
}

#[test]
fn rust_macro_tests_unit_module_with_macro_from_another_file_gets_module_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/unit_shared/tests.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(
            changed,
            "package(alpha-pkg) & test(/^unit_shared::tests::/)"
        )
    );
}

#[test]
fn rust_macro_tests_inline_test_module_with_macro_gets_module_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/inline.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & test(/^inline::/)")
    );
}

#[test]
fn rust_macro_tests_source_file_without_test_selects_nothing() {
    let dir = fixture();
    assert_eq!(
        affected_filters(dir.path(), "crates/alpha/src/plain.rs"),
        Vec::<(String, String)>::new()
    );
}

#[test]
fn rust_macro_tests_source_file_with_macro_without_test_selects_nothing() {
    let dir = fixture();
    assert_eq!(
        affected_filters(dir.path(), "crates/alpha/src/plain_macro.rs"),
        Vec::<(String, String)>::new()
    );
}

#[test]
fn rust_macro_tests_oversized_target_without_parse_is_kept() {
    let dir = fixture();
    let changed = "crates/alpha/tests/oversized.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg) & binary(oversized)")
    );
}

#[test]
fn rust_macro_tests_unit_module_with_test_inside_macro_repetition_gets_module_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/unit_repetition/tests.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(
            changed,
            "package(alpha-pkg) & test(/^unit_repetition::tests::/)"
        )
    );
}

#[test]
fn rust_macro_tests_change_of_source_macro_definition_selects_the_package() {
    let dir = fixture();
    let changed = "crates/alpha/src/macros.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg)")
    );
}
