use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use soll_cli::graph_builder::{build_graph, GraphBuildOptions, GraphInput};
use soll_cli::trace_audit::static_closure;
use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_plugin::registry::PluginRegistry;
use tempfile::TempDir;

const SOURCES: &[(&str, &str)] = &[
    (
        "soll.toml",
        "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = true\n",
    ),
    ("package.json", "{\"name\":\"closure-fixture\",\"private\":true,\"type\":\"module\"}\n"),
    (
        "vitest.config.mjs",
        "export default { test: { setupFiles: [\"./test/setup.mjs\"] } };\n",
    ),
    ("test/setup.mjs", "import \"../src/setup-helper.mjs\";\n"),
    ("src/setup-helper.mjs", "export const helper = 0;\n"),
    ("assets/data.json", "{}\n"),
    ("assets/style.css", "body {}\n"),
    ("src/cycle-a.mjs", "import \"./cycle-b.mjs\";\nexport const cycleA = 8;\n"),
    ("src/cycle-b.mjs", "import \"./cycle-a.mjs\";\nexport const cycleB = 9;\n"),
    ("src/a.mjs", "export const a = 1;\n"),
    ("src/b.mjs", "export const b = 2;\n"),
    ("src/star.mjs", "export const star = 3;\nexport * from \"./star-leaf.mjs\";\n"),
    ("src/star-leaf.mjs", "export const leaf = 4;\n"),
    ("src/side-effect.mjs", "globalThis.sideEffect = true;\n"),
    ("src/lazy.mjs", "export const lazy = 5;\n"),
    ("src/types.ts", "export type Id = number;\n"),
    ("src/deep.ts", "export const deep = 6;\n"),
    ("src/unrelated.mjs", "export const unrelated = 7;\n"),
    ("src/importer-of-a.mjs", "import { a } from \"./a.mjs\";\nexport const twice = a * 2;\n"),
    (
        "src/barrel.mjs",
        "export { a } from \"./a.mjs\";\nexport { b } from \"./b.mjs\";\nexport * from \"./star.mjs\";\n",
    ),
    (
        "test/main.test.ts",
        "import type { Id } from \"../src/types\";\nimport { a } from \"../src/barrel.mjs\";\nimport \"../src/side-effect.mjs\";\nimport data from \"../assets/data.json\" with { type: \"json\" };\nimport \"../assets/style.css\";\nimport \"../src/cycle-a.mjs\";\n\nconst id: Id = a;\nconst lazy = await import(\"../src/lazy.mjs\");\nconsole.log(id, lazy, data);\n",
    ),
    (
        "test/other.test.ts",
        "import { deep } from \"../src/deep\";\nconsole.log(deep);\n",
    ),
];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_fixture(root: &Path) {
    for (path, content) in SOURCES {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
}

fn build(root: &Path) -> GraphInput {
    let (config, _warnings) = SollConfig::load_or_default(root, &OsFs).expect("load config");
    let plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .expect("plugin config");
    build_graph(
        root,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache: None,
            config,
        },
    )
    .expect("build graph")
}

fn files_that_select(input: &GraphInput, test: &str) -> BTreeSet<String> {
    let graph = &input.result.graph;
    let test_id = test_id(input, test);
    graph
        .nodes_by_path()
        .filter(|node| AffectedSet::compute_for_tests(&[node.file_id], graph).is_affected(test_id))
        .map(|node| node.path.as_str().to_owned())
        .collect()
}

fn test_id(input: &GraphInput, test: &str) -> FileId {
    FileId::new(
        input
            .result
            .interner
            .lookup(test)
            .expect("test is interned"),
    )
}

fn paths(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn the_static_closure_is_the_set_of_files_whose_change_selects_the_test() {
    let dir = TempDir::new().expect("create temp dir");
    write_fixture(dir.path());
    let input = build(dir.path());
    for test in ["test/main.test.ts", "test/other.test.ts"] {
        let closure = static_closure(&input.result.graph, &input.result.interner, test)
            .expect("test is in the graph");
        let selecting = files_that_select(&input, test);
        let only_in_closure: Vec<_> = closure.difference(&selecting).collect();
        let only_selecting: Vec<_> = selecting.difference(&closure).collect();
        assert!(
            only_in_closure.is_empty() && only_selecting.is_empty(),
            "{test}\nonly in the closure: {only_in_closure:?}\nonly selecting: {only_selecting:?}"
        );
    }
}

#[test]
fn the_static_closure_of_the_fixture_test_has_the_expected_files() {
    let dir = TempDir::new().expect("create temp dir");
    write_fixture(dir.path());
    let input = build(dir.path());
    let closure = static_closure(
        &input.result.graph,
        &input.result.interner,
        "test/main.test.ts",
    )
    .expect("test is in the graph");
    let expected = paths(&[
        "test/main.test.ts",
        "src/barrel.mjs",
        "src/a.mjs",
        "src/b.mjs",
        "src/star.mjs",
        "src/side-effect.mjs",
        "src/star-leaf.mjs",
        "src/lazy.mjs",
        "src/cycle-a.mjs",
        "src/cycle-b.mjs",
        "assets/data.json",
        "assets/style.css",
        "vitest.config.mjs",
        "test/setup.mjs",
        "src/setup-helper.mjs",
    ]);
    let missing: Vec<_> = expected.difference(&closure).collect();
    assert!(
        missing.is_empty(),
        "missing from the closure: {missing:?}\n{closure:?}"
    );
    for outside in [
        "src/types.ts",
        "src/unrelated.mjs",
        "src/importer-of-a.mjs",
        "src/deep.ts",
        "test/other.test.ts",
    ] {
        assert!(!closure.contains(outside), "{outside} is in {closure:?}");
    }
}
