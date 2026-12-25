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

const OVERSIZED_BYTES: usize = 2 * 1024 * 1024 + 1024;
const LARGE_BYTES: usize = 150 * 1024;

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
        "#[macro_use]\nmod macros;\nmod inline;\nmod plain;\nmod plain_macro;\nmod unit_local;\nmod unit_proptest;\nmod unit_shared;\nmod unit_repetition;\nmod oversized_unit;\nmod oversized_plain;\n",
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
        &format!(
            "#[test]\nfn runs() {{}}\n\n// {}\n",
            "x".repeat(OVERSIZED_BYTES)
        ),
    );
    write(
        root,
        "crates/alpha/src/oversized_unit.rs",
        &format!(
            "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn only_test() {{}}\n}}\n\n// {}\n",
            "x".repeat(OVERSIZED_BYTES)
        ),
    );
    write(
        root,
        "crates/alpha/src/oversized_plain.rs",
        &format!(
            "pub fn plain() {{}}\n\n// {}\n",
            "x".repeat(OVERSIZED_BYTES)
        ),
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

const TEST_ATTRIBUTES: [(&str, &str, &str); 7] = [
    ("tokio", "#[tokio::test]", "async fn"),
    ("rstest", "#[rstest]", "fn"),
    ("test_case", "#[test_case(1)]", "fn"),
    (
        "cfg_attr_tokio",
        "#[cfg_attr(test, tokio::test)]",
        "async fn",
    ),
    (
        "cfg_attr_list",
        "#[cfg_attr(all(test, unix), allow(unused), tokio::test(flavor = \"multi_thread\"))]",
        "async fn",
    ),
    (
        "cfg_attr_nested",
        "#[cfg_attr(unix, cfg_attr(test, rstest))]",
        "fn",
    ),
    ("wasm", "#[wasm_bindgen_test]", "fn"),
];

fn test_source(kind: &str, name: &str, attribute: &str, keyword: &str, crate_name: &str) -> String {
    let header = format!("use {crate_name}::dep;\n\n");
    if kind == "macro" {
        format!(
            "{header}macro_rules! gen_{name} {{\n    ($name:ident) => {{\n        {attribute}\n        {keyword} $name() {{}}\n    }};\n}}\n\ngen_{name}!(first);\n\nfn uses() {{\n    dep::helper();\n}}\n"
        )
    } else {
        format!("{header}{attribute}\n{keyword} runs() {{\n    dep::helper();\n}}\n")
    }
}

fn attribute_fixture() -> TempDir {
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
    let mut modules = String::from("pub mod dep;\n");
    write(root, "crates/alpha/src/dep.rs", "pub fn helper() {}\n");
    for (name, attribute, keyword) in TEST_ATTRIBUTES {
        for kind in ["macro", "plain"] {
            let module = format!("unit_{kind}_{name}");
            modules.push_str(&format!("mod {module};\n"));
            write(
                root,
                &format!("crates/alpha/src/{module}.rs"),
                "#[cfg(test)]\nmod tests;\n",
            );
            write(
                root,
                &format!("crates/alpha/src/{module}/tests.rs"),
                &test_source(kind, name, attribute, keyword, "crate"),
            );
            write(
                root,
                &format!("crates/alpha/tests/{kind}_{name}.rs"),
                &test_source(kind, name, attribute, keyword, "alpha_pkg"),
            );
        }
    }
    modules.push_str("mod unit_control;\nmod unit_control_cfg_attr;\n");
    write(root, "crates/alpha/src/lib.rs", &modules);
    write(
        root,
        "crates/alpha/src/unit_control.rs",
        "#[cfg(test)]\nmod tests;\n",
    );
    write(
        root,
        "crates/alpha/src/unit_control/tests.rs",
        "use crate::dep;\n\nmacro_rules! gen_control {\n    ($name:ident) => {\n        #[derive(Debug)]\n        #[allow(dead_code)]\n        #[cfg(test)]\n        #[should_panic]\n        #[ignore]\n        #[contest]\n        #[rstest_helper]\n        #[test_cases]\n        fn $name() {}\n    };\n}\n\ngen_control!(first);\n\nfn uses() {\n    dep::helper();\n}\n",
    );
    write(
        root,
        "crates/alpha/src/unit_control_cfg_attr.rs",
        "#[cfg(test)]\nmod tests;\n",
    );
    write(
        root,
        "crates/alpha/src/unit_control_cfg_attr/tests.rs",
        "use crate::dep;\n\nmacro_rules! gen_control {\n    ($name:ident) => {\n        #[cfg_attr(test, derive(Debug))]\n        #[cfg_attr(test, allow(dead_code))]\n        #[cfg_attr(feature = \"test\", inline)]\n        fn $name() {}\n    };\n}\n\ngen_control!(first);\n\n#[cfg_attr(test, derive(Debug))]\n#[cfg_attr(all(test, unix), allow(dead_code), inline)]\n#[cfg_attr(test, should_panic)]\nfn plain() {}\n\nfn uses() {\n    dep::helper();\n}\n",
    );
    dir
}

fn attribute_filter(path: &str, binary: bool) -> (String, String) {
    let filter = if binary {
        let target = path
            .trim_start_matches("crates/alpha/tests/")
            .trim_end_matches(".rs");
        format!("package(alpha-pkg) & binary({target})")
    } else {
        let module = path
            .trim_start_matches("crates/alpha/src/")
            .trim_end_matches(".rs")
            .replace('/', "::");
        format!("package(alpha-pkg) & test(/^{module}::/)")
    };
    (path.to_owned(), filter)
}

fn assert_dependency_change_selects(path: &str, binary: bool) {
    let dir = attribute_fixture();
    let selected = affected_filters(dir.path(), "crates/alpha/src/dep.rs");
    assert!(
        selected.contains(&attribute_filter(path, binary)),
        "{path} missing from {selected:?}"
    );
}

#[test]
fn rust_test_attributes_unit_module_tokio_test_in_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_macro_tokio/tests.rs", false);
}

#[test]
fn rust_test_attributes_unit_module_rstest_in_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_macro_rstest/tests.rs", false);
}

#[test]
fn rust_test_attributes_unit_module_test_case_in_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_macro_test_case/tests.rs", false);
}

#[test]
fn rust_test_attributes_unit_module_tokio_test_outside_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_plain_tokio/tests.rs", false);
}

#[test]
fn rust_test_attributes_unit_module_rstest_outside_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_plain_rstest/tests.rs", false);
}

#[test]
fn rust_test_attributes_unit_module_test_case_outside_macro_gets_module_filter() {
    assert_dependency_change_selects("crates/alpha/src/unit_plain_test_case/tests.rs", false);
}

#[test]
fn rust_test_attributes_target_tokio_test_in_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/macro_tokio.rs", true);
}

#[test]
fn rust_test_attributes_target_rstest_in_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/macro_rstest.rs", true);
}

#[test]
fn rust_test_attributes_target_test_case_in_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/macro_test_case.rs", true);
}

#[test]
fn rust_test_attributes_target_tokio_test_outside_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/plain_tokio.rs", true);
}

#[test]
fn rust_test_attributes_target_rstest_outside_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/plain_rstest.rs", true);
}

#[test]
fn rust_test_attributes_target_test_case_outside_macro_gets_binary_filter() {
    assert_dependency_change_selects("crates/alpha/tests/plain_test_case.rs", true);
}

fn assert_attribute_selected_everywhere(name: &str) {
    let dir = attribute_fixture();
    let selected = affected_filters(dir.path(), "crates/alpha/src/dep.rs");
    let missing: Vec<String> = [
        (
            format!("crates/alpha/src/unit_macro_{name}/tests.rs"),
            false,
        ),
        (
            format!("crates/alpha/src/unit_plain_{name}/tests.rs"),
            false,
        ),
        (format!("crates/alpha/tests/macro_{name}.rs"), true),
        (format!("crates/alpha/tests/plain_{name}.rs"), true),
    ]
    .into_iter()
    .filter(|(path, binary)| !selected.contains(&attribute_filter(path, *binary)))
    .map(|(path, _)| path)
    .collect();
    assert!(missing.is_empty(), "missing {missing:?} from {selected:?}");
}

#[test]
fn rust_test_attributes_cfg_attr_with_tokio_test_is_counted() {
    assert_attribute_selected_everywhere("cfg_attr_tokio");
}

#[test]
fn rust_test_attributes_cfg_attr_with_a_test_attribute_in_a_list_is_counted() {
    assert_attribute_selected_everywhere("cfg_attr_list");
}

#[test]
fn rust_test_attributes_nested_cfg_attr_with_rstest_is_counted() {
    assert_attribute_selected_everywhere("cfg_attr_nested");
}

#[test]
fn rust_test_attributes_wasm_bindgen_test_is_counted() {
    assert_attribute_selected_everywhere("wasm");
}

#[test]
fn rust_test_attributes_macro_without_test_attribute_selects_nothing_extra() {
    let dir = attribute_fixture();
    let selected = affected_filters(dir.path(), "crates/alpha/src/dep.rs");
    assert!(!selected.is_empty(), "nothing selected");
    assert!(
        selected
            .iter()
            .all(|(path, _)| !path.contains("unit_control")),
        "selected {selected:?}"
    );
}

#[test]
fn rust_oversized_source_file_with_the_only_test_of_a_module_gets_the_package_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/oversized_unit.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg)")
    );
}

#[test]
fn rust_oversized_source_file_without_a_visible_test_gets_the_package_filter() {
    let dir = fixture();
    let changed = "crates/alpha/src/oversized_plain.rs";
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect(changed, "package(alpha-pkg)")
    );
}

fn large_fixture() -> TempDir {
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
        "pub mod dep;\nmod large_unit;\n",
    );
    write(root, "crates/alpha/src/dep.rs", "pub fn helper() {}\n");
    write(
        root,
        "crates/alpha/src/large_unit.rs",
        "#[cfg(test)]\nmod tests;\n",
    );
    let padding = "x".repeat(LARGE_BYTES);
    write(
        root,
        "crates/alpha/src/large_unit/tests.rs",
        &format!(
            "use crate::dep;\n\n#[test]\nfn runs() {{\n    dep::helper();\n}}\n\n// {padding}\n"
        ),
    );
    write(
        root,
        "crates/alpha/tests/large_target.rs",
        &format!("use alpha_pkg::dep;\n\n#[test]\nfn runs() {{\n    dep::helper();\n}}\n\n// {padding}\n"),
    );
    dir
}

#[test]
fn rust_large_source_unit_module_above_100_kib_is_selected_by_a_changed_import() {
    let dir = large_fixture();
    let selected = affected_filters(dir.path(), "crates/alpha/src/dep.rs");
    assert!(
        selected.contains(&(
            "crates/alpha/src/large_unit/tests.rs".to_owned(),
            "package(alpha-pkg) & test(/^large_unit::tests::/)".to_owned()
        )),
        "unit module missing from {selected:?}"
    );
}

#[test]
fn rust_large_source_test_target_above_100_kib_is_selected_by_a_changed_import() {
    let dir = large_fixture();
    let selected = affected_filters(dir.path(), "crates/alpha/src/dep.rs");
    assert!(
        selected.contains(&(
            "crates/alpha/tests/large_target.rs".to_owned(),
            "package(alpha-pkg) & binary(large_target)".to_owned()
        )),
        "test target missing from {selected:?}"
    );
}

const SHALLOW_CALLS: usize = 100;
const DEEP_CALLS: usize = 300;

fn router_source(head: &str, calls: usize) -> String {
    format!(
        "{head}\nfn walk(b: B) {{ b{}; }}\n\n#[test]\nfn routes() {{}}\n",
        ".a()".repeat(calls)
    )
}

fn deep_fixture(lib: &str, files: &[(&str, String)]) -> TempDir {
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
    write(root, "crates/alpha/src/lib.rs", lib);
    for (path, content) in files {
        write(root, &format!("crates/alpha/{path}"), content);
    }
    dir
}

fn router_filter(calls: usize) -> String {
    if calls > SHALLOW_CALLS {
        "package(alpha-pkg)".to_owned()
    } else {
        "package(alpha-pkg) & test(/^router::/)".to_owned()
    }
}

fn assert_router_selected(dir: &TempDir, changed: &str, calls: usize) {
    assert_eq!(
        affected_filters(dir.path(), changed),
        expect("crates/alpha/src/router.rs", &router_filter(calls)),
    );
}

fn assert_router_selected_for_both_depths(
    head: &str,
    lib: &str,
    others: &[(&str, &str)],
    changed: &str,
) {
    for calls in [SHALLOW_CALLS, DEEP_CALLS] {
        let mut files = vec![("src/router.rs", router_source(head, calls))];
        files.extend(others.iter().map(|(p, c)| (*p, (*c).to_owned())));
        let dir = deep_fixture(lib, &files);
        assert_router_selected(&dir, changed, calls);
    }
}

#[test]
fn rust_deep_file_use_edge_selects_the_importer_at_both_depths() {
    assert_router_selected_for_both_depths(
        "use crate::dep;",
        "pub mod dep;\nmod router;\n",
        &[("src/dep.rs", "pub fn helper() {}\n")],
        "crates/alpha/src/dep.rs",
    );
}

#[test]
fn rust_deep_file_mod_edge_selects_the_declaring_file_at_both_depths() {
    assert_router_selected_for_both_depths(
        "mod child;",
        "mod router;\n",
        &[("src/router/child.rs", "pub fn helper() {}\n")],
        "crates/alpha/src/router/child.rs",
    );
}

#[test]
fn rust_deep_file_use_inside_a_function_selects_like_a_shallow_file() {
    for calls in [SHALLOW_CALLS, DEEP_CALLS] {
        let dir = deep_fixture(
            "pub mod dep;\nmod router;\n",
            &[
                (
                    "src/router.rs",
                    router_source(
                        "fn inner() {\n    use crate::dep;\n    dep::helper();\n}",
                        calls,
                    ),
                ),
                ("src/dep.rs", "pub fn helper() {}\n".to_owned()),
            ],
        );
        assert_eq!(
            affected_filters(dir.path(), "crates/alpha/src/dep.rs"),
            Vec::<(String, String)>::new(),
            "{calls} calls"
        );
    }
}

#[test]
fn rust_deep_file_path_override_edge_selects_the_declaring_file() {
    assert_router_selected_for_both_depths(
        "#[path = \"custom/body.rs\"]\nmod body;",
        "mod router;\n",
        &[("src/router/custom/body.rs", "pub fn helper() {}\n")],
        "crates/alpha/src/router/custom/body.rs",
    );
}

#[test]
fn rust_deep_file_glob_use_edge_selects_the_importer() {
    assert_router_selected_for_both_depths(
        "use crate::dep::*;",
        "pub mod dep;\nmod router;\n",
        &[("src/dep.rs", "pub fn helper() {}\n")],
        "crates/alpha/src/dep.rs",
    );
}

#[test]
fn rust_deep_file_nested_use_list_edge_selects_the_importer() {
    assert_router_selected_for_both_depths(
        "use crate::{dep::{self, helper}, other};",
        "pub mod dep;\npub mod other;\nmod router;\n",
        &[
            ("src/dep.rs", "pub fn helper() {}\n"),
            ("src/other.rs", "pub fn more() {}\n"),
        ],
        "crates/alpha/src/dep.rs",
    );
}

#[test]
fn rust_deep_file_macro_use_edge_selects_the_declaring_file() {
    assert_router_selected_for_both_depths(
        "#[macro_use]\nmod macros;",
        "mod router;\n",
        &[(
            "src/router/macros.rs",
            "macro_rules! twice { ($e:expr) => { $e + $e }; }\n",
        )],
        "crates/alpha/src/router/macros.rs",
    );
}

const TEST_MACRO_FILE: &str = "#[macro_export]\nmacro_rules! gen_tests {\n    ($name:ident) => {\n        #[test]\n        fn $name() {}\n    };\n}\n";

#[test]
fn rust_deep_file_call_of_a_test_macro_gives_the_defining_file_the_package_filter() {
    for calls in [SHALLOW_CALLS, DEEP_CALLS] {
        let dir = deep_fixture(
            "#[macro_use]\nmod macros;\nmod router;\n",
            &[
                ("src/macros.rs", TEST_MACRO_FILE.to_owned()),
                (
                    "src/router.rs",
                    format!(
                        "gen_tests!(routed);\n\nfn walk(b: B) {{ b{}; }}\n",
                        ".a()".repeat(calls)
                    ),
                ),
            ],
        );
        assert_eq!(
            affected_filters(dir.path(), "crates/alpha/src/macros.rs"),
            expect("crates/alpha/src/macros.rs", "package(alpha-pkg)"),
            "{calls} calls"
        );
    }
}

#[test]
fn rust_deep_file_definition_of_a_test_macro_gives_the_caller_a_module_filter() {
    for calls in [SHALLOW_CALLS, DEEP_CALLS] {
        let dir = deep_fixture(
            "#[macro_use]\nmod macros;\nmod caller;\n",
            &[
                (
                    "src/macros.rs",
                    format!(
                        "{TEST_MACRO_FILE}\nfn walk(b: B) {{ b{}; }}\n",
                        ".a()".repeat(calls)
                    ),
                ),
                ("src/caller.rs", "gen_tests!(called);\n".to_owned()),
            ],
        );
        assert_eq!(
            affected_filters(dir.path(), "crates/alpha/src/caller.rs"),
            expect(
                "crates/alpha/src/caller.rs",
                "package(alpha-pkg) & test(/^caller::/)"
            ),
            "{calls} calls"
        );
    }
}
