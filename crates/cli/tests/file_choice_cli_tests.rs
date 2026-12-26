use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const SOURCE: &str = "export const value = 1;\n";
const DECLARATION: &str = "export declare const value: number;\n";

fn importer(specifier: &str) -> String {
    format!("import {{ value }} from \"{specifier}\";\n\nexport const values = [value];\n")
}

fn fixture_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        (
            "package.json".into(),
            r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"] }"#.into(),
        ),
        (
            "tsconfig.json".into(),
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@paths/*": ["src/*"], "@exact": ["src/exact.ts"], "@exactjs": ["src/exactjs.js"], "@dual/*": ["lib/*"] } } }"#
                .into(),
        ),
        (
            "vitest.config.ts".into(),
            "export default { resolve: { alias: { '@alias': './src' } } };\n".into(),
        ),
        (
            "vite.config.ts".into(),
            "export default { resolve: { alias: { '@vite': './src', '@dual': './dualsrc' } } };\n"
                .into(),
        ),
        ("src/viapaths.ts".into(), SOURCE.into()),
        ("src/viapaths.js".into(), SOURCE.into()),
        ("src/viaalias.ts".into(), SOURCE.into()),
        ("src/viaalias.js".into(), SOURCE.into()),
        (
            "packages/entry/package.json".into(),
            r#"{ "name": "@acme/entry", "version": "1.0.0", "main": "./src/index.js" }"#.into(),
        ),
        ("packages/entry/src/index.ts".into(), SOURCE.into()),
        ("packages/entry/src/index.js".into(), SOURCE.into()),
        (
            "packages/subpath/package.json".into(),
            r#"{ "name": "@acme/subpath", "version": "1.0.0", "exports": { "./util": "./src/util.js" } }"#
                .into(),
        ),
        ("packages/subpath/src/util.ts".into(), SOURCE.into()),
        ("packages/subpath/src/util.js".into(), SOURCE.into()),
        ("src/literal.ts".into(), SOURCE.into()),
        ("src/literal.js".into(), SOURCE.into()),
        ("src/queried.ts".into(), SOURCE.into()),
        ("src/queried.js".into(), SOURCE.into()),
        ("src/util.ts".into(), SOURCE.into()),
        ("src/util.js".into(), SOURCE.into()),
        ("src/folder/index.ts".into(), SOURCE.into()),
        ("src/folder/index.js".into(), SOURCE.into()),
        ("src/explicit.js".into(), SOURCE.into()),
        ("src/explicit/index.ts".into(), SOURCE.into()),
        ("src/comp.d.ts".into(), DECLARATION.into()),
        ("src/comp.jsx".into(), SOURCE.into()),
        ("src/typed.d.ts".into(), DECLARATION.into()),
        ("src/typed.js".into(), SOURCE.into()),
        ("src/typed.jsx".into(), SOURCE.into()),
        ("src/mixed.ts".into(), SOURCE.into()),
        ("src/mixed.js".into(), SOURCE.into()),
        ("src/typedfolder/index.ts".into(), SOURCE.into()),
        ("src/typedfolder/index.js".into(), SOURCE.into()),
        ("src/module.ts".into(), SOURCE.into()),
        ("src/module.mjs".into(), SOURCE.into()),
        ("src/named.ts".into(), SOURCE.into()),
        ("src/named.js".into(), SOURCE.into()),
        ("src/exact.ts".into(), SOURCE.into()),
        ("src/exact.js".into(), SOURCE.into()),
        ("src/exactjs.ts".into(), SOURCE.into()),
        ("src/exactjs.js".into(), SOURCE.into()),
        ("src/pinned.ts".into(), SOURCE.into()),
        ("src/pinned.js".into(), SOURCE.into()),
        ("src/viavite.ts".into(), SOURCE.into()),
        ("src/viavite.js".into(), SOURCE.into()),
        ("lib/dual.ts".into(), SOURCE.into()),
        ("dualsrc/dual.ts".into(), SOURCE.into()),
        ("dualsrc/dual.js".into(), SOURCE.into()),
        ("index.ts".into(), SOURCE.into()),
        ("index.js".into(), SOURCE.into()),
        ("src/typedfolder/self.test.ts".into(), importer("./")),
        ("src/typedfolder/dot.test.ts".into(), importer(".")),
        ("src/slashfolder.test.ts".into(), importer("./typedfolder/")),
        ("root.test.ts".into(), importer(".")),
        ("src/jsxdecl.d.ts".into(), DECLARATION.into()),
        ("src/jsxdecl.js".into(), SOURCE.into()),
        ("src/jsxdecl.jsx".into(), SOURCE.into()),
        ("src/jestjsx.ts".into(), SOURCE.into()),
        ("src/jestjsx.jsx".into(), SOURCE.into()),
        ("src/jestpaths.ts".into(), SOURCE.into()),
        ("src/jestpaths.jsx".into(), SOURCE.into()),
        ("src/cjsts.ts".into(), SOURCE.into()),
        ("src/cjsts.cjs".into(), SOURCE.into()),
        ("src/cjstsx.tsx".into(), SOURCE.into()),
        ("src/cjstsx.cjs".into(), SOURCE.into()),
        ("src/cjsjsx.jsx".into(), SOURCE.into()),
        ("src/cjsjsx.cjs".into(), SOURCE.into()),
        ("src/ctstsx.tsx".into(), SOURCE.into()),
        ("src/ctstsx.cts".into(), SOURCE.into()),
        ("src/styled.ts".into(), "import \"./styled.css\";\nexport const value = 1;\n".into()),
        ("src/styled.js".into(), SOURCE.into()),
        ("src/styled.css".into(), "@import \"./styled-base.css\";\n.styled {}\n".into()),
        ("src/styled-base.css".into(), ".base {}\n".into()),
    ];
    for (test, specifier) in [
        ("test/literal.test.ts", "../src/literal.js"),
        ("test/queried.test.ts", "../src/queried.js?v=1"),
        ("test/util.test.js", "../src/util"),
        ("test/folder.test.js", "../src/folder"),
        ("test/explicit.test.js", "../src/explicit/index"),
        ("test/comp.test.ts", "../src/comp"),
        ("test/typed.test.ts", "../src/typed"),
        ("test/mixed.test.ts", "../src/mixed"),
        ("test/typedfolder.test.ts", "../src/typedfolder"),
        ("test/module.test.ts", "../src/module"),
        ("test/named.test.ts", "../src/named.ts"),
        ("test/viapaths.test.ts", "@paths/viapaths"),
        ("test/viaalias.test.ts", "@alias/viaalias"),
        ("test/entry.test.ts", "@acme/entry"),
        ("test/subpath.test.ts", "@acme/subpath/util"),
        ("test/exact.test.ts", "@exact"),
        ("test/exactjs.test.ts", "@exactjs"),
        ("test/pinned.test.ts", "@paths/pinned.js"),
        ("test/viavite.test.ts", "@vite/viavite"),
        ("test/dual.test.ts", "@dual/dual"),
        ("test/up.test.ts", ".."),
        ("test/upslash.test.ts", "../"),
        ("test/jsxdecl.test.ts", "../src/jsxdecl.js"),
        ("test/jestjsx.test.ts", "../src/jestjsx"),
        ("test/jestpaths.test.ts", "@paths/jestpaths"),
        ("test/cjsts.test.ts", "../src/cjsts"),
        ("test/cjstsx.test.ts", "../src/cjstsx"),
        ("test/cjsjsx.test.ts", "../src/cjsjsx"),
        ("test/ctstsx.test.ts", "../src/ctstsx"),
        ("test/styled.test.ts", "../src/styled"),
    ] {
        files.push((test.into(), importer(specifier)));
    }
    files
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const JEST_DEPENDENCY: (&str, &str) = (
    "package.json",
    r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "devDependencies": { "jest": "30.0.0" } }"#,
);
const JEST_CONFIG: (&str, &str) = ("jest.config.js", "module.exports = {};\n");
const JEST_KEY: (&str, &str) = (
    "package.json",
    r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "jest": {} }"#,
);

fn repository_with(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut files = fixture_files();
    for (path, content) in extra {
        files.retain(|(existing, _)| existing != path);
        files.push(((*path).into(), (*content).into()));
    }
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn selected(root: &Path, changed: &str, task: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(task)
        .args(["--no-cache", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {stdout}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

const TASKS: [&[&str]; 2] = [&[], &["--task", "test"]];

fn assert_selects(changed: &str, reader: &str) {
    assert_selects_with(&[], changed, reader);
}

fn assert_selects_with(extra: &[(&str, &str)], changed: &str, reader: &str) {
    let repository = repository_with(extra);
    for task in TASKS {
        let files = selected(repository.path(), changed, task);
        assert!(
            files.contains(reader),
            "{changed} does not select {reader} with {task:?}; selected: {files:?}"
        );
    }
}

fn assert_does_not_select(changed: &str, reader: &str) {
    assert_does_not_select_with(&[], changed, reader);
}

fn assert_does_not_select_with(extra: &[(&str, &str)], changed: &str, reader: &str) {
    let repository = repository_with(extra);
    for task in TASKS {
        let files = selected(repository.path(), changed, task);
        assert!(
            !files.contains(reader),
            "{changed} selects {reader} with {task:?}; selected: {files:?}"
        );
    }
}

#[test]
fn javascript_extension_import_selects_on_change_of_the_file_on_disk() {
    assert_selects("src/literal.js", "test/literal.test.ts");
    assert_selects("src/queried.js", "test/queried.test.ts");
}

#[test]
fn javascript_extension_import_keeps_the_typescript_edge() {
    assert_selects("src/literal.ts", "test/literal.test.ts");
    assert_selects("src/queried.ts", "test/queried.test.ts");
}

#[test]
fn extensionless_import_from_javascript_selects_on_change_of_the_javascript_file() {
    assert_selects("src/util.js", "test/util.test.js");
    assert_selects("src/folder/index.js", "test/folder.test.js");
}

#[test]
fn extensionless_import_from_javascript_keeps_the_typescript_edge() {
    assert_selects("src/util.ts", "test/util.test.js");
    assert_selects("src/folder/index.ts", "test/folder.test.js");
}

#[test]
fn explicit_index_import_does_not_select_on_change_of_the_file_with_the_folder_name() {
    assert_selects("src/explicit/index.ts", "test/explicit.test.js");
    assert_does_not_select("src/explicit.js", "test/explicit.test.js");
}

#[test]
fn declaration_import_selects_on_change_of_the_jsx_file_beside_it() {
    assert_selects("src/comp.jsx", "test/comp.test.ts");
    assert_selects("src/comp.d.ts", "test/comp.test.ts");
}

#[test]
fn declaration_import_keeps_the_javascript_edge_beside_the_jsx_edge() {
    assert_selects("src/typed.js", "test/typed.test.ts");
    assert_selects("src/typed.jsx", "test/typed.test.ts");
    assert_selects("src/typed.d.ts", "test/typed.test.ts");
}

#[test]
fn extensionless_import_from_typescript_selects_on_change_of_the_javascript_file() {
    assert_selects("src/mixed.js", "test/mixed.test.ts");
    assert_selects("src/typedfolder/index.js", "test/typedfolder.test.ts");
    assert_selects("src/module.mjs", "test/module.test.ts");
}

#[test]
fn extensionless_import_from_typescript_keeps_the_typescript_edge() {
    assert_selects("src/mixed.ts", "test/mixed.test.ts");
    assert_selects("src/typedfolder/index.ts", "test/typedfolder.test.ts");
    assert_selects("src/module.ts", "test/module.test.ts");
}

#[test]
fn import_with_the_typescript_extension_does_not_select_on_change_of_the_javascript_file() {
    assert_selects("src/named.ts", "test/named.test.ts");
    assert_does_not_select("src/named.js", "test/named.test.ts");
}

#[test]
fn tsconfig_paths_import_selects_on_change_of_the_javascript_file() {
    assert_selects("src/viapaths.js", "test/viapaths.test.ts");
}

#[test]
fn vitest_alias_import_selects_on_change_of_the_javascript_file() {
    assert_selects("src/viaalias.js", "test/viaalias.test.ts");
}

#[test]
fn workspace_package_entry_selects_on_change_of_the_javascript_file() {
    assert_selects("packages/entry/src/index.js", "test/entry.test.ts");
}

#[test]
fn workspace_package_subpath_selects_on_change_of_the_javascript_file() {
    assert_selects("packages/subpath/src/util.js", "test/subpath.test.ts");
}

#[test]
fn alias_and_package_imports_keep_the_typescript_edge() {
    assert_selects("src/viapaths.ts", "test/viapaths.test.ts");
    assert_selects("src/viaalias.ts", "test/viaalias.test.ts");
    assert_selects("packages/entry/src/index.ts", "test/entry.test.ts");
    assert_selects("packages/subpath/src/util.ts", "test/subpath.test.ts");
}

#[test]
fn tsconfig_paths_import_keeps_the_edge_that_main_resolves() {
    assert_selects("src/exact.ts", "test/exact.test.ts");
    assert_selects("src/exactjs.ts", "test/exactjs.test.ts");
    assert_selects("src/pinned.ts", "test/pinned.test.ts");
}

#[test]
fn tsconfig_paths_import_selects_on_change_of_the_javascript_file_that_the_import_names() {
    assert_selects("src/exactjs.js", "test/exactjs.test.ts");
    assert_selects("src/pinned.js", "test/pinned.test.ts");
}

#[test]
fn vite_alias_import_keeps_the_edge_that_main_resolves() {
    assert_selects("src/viavite.ts", "test/viavite.test.ts");
    assert_selects("src/viaalias.ts", "test/viaalias.test.ts");
}

#[test]
fn relative_vite_and_vitest_alias_imports_select_on_change_of_the_javascript_file() {
    assert_selects("src/viaalias.js", "test/viaalias.test.ts");
    assert_selects("src/viavite.js", "test/viavite.test.ts");
}

#[test]
fn paths_and_vite_alias_imports_keep_both_typescript_edges() {
    assert_selects("lib/dual.ts", "test/dual.test.ts");
    assert_selects("dualsrc/dual.ts", "test/dual.test.ts");
}

#[test]
fn paths_and_vite_alias_imports_select_on_change_of_the_javascript_file_of_the_alias() {
    assert_selects("dualsrc/dual.js", "test/dual.test.ts");
}

#[test]
fn import_of_a_folder_with_a_dot_or_a_slash_keeps_the_typescript_edge() {
    assert_selects("index.ts", "root.test.ts");
    assert_selects("index.ts", "test/up.test.ts");
    assert_selects("index.ts", "test/upslash.test.ts");
    assert_selects("src/typedfolder/index.ts", "src/typedfolder/self.test.ts");
    assert_selects("src/typedfolder/index.ts", "src/typedfolder/dot.test.ts");
    assert_selects("src/typedfolder/index.ts", "src/slashfolder.test.ts");
}

#[test]
fn import_of_a_folder_with_a_dot_or_a_slash_selects_on_change_of_the_index_javascript_file() {
    assert_selects("index.js", "root.test.ts");
    assert_selects("index.js", "test/up.test.ts");
    assert_selects("index.js", "test/upslash.test.ts");
    assert_selects("src/typedfolder/index.js", "src/typedfolder/self.test.ts");
    assert_selects("src/typedfolder/index.js", "src/typedfolder/dot.test.ts");
    assert_selects("src/typedfolder/index.js", "src/slashfolder.test.ts");
}

#[test]
fn javascript_extension_import_of_a_declaration_does_not_select_on_change_of_the_jsx_file() {
    assert_selects("src/jsxdecl.js", "test/jsxdecl.test.ts");
    assert_selects("src/jsxdecl.d.ts", "test/jsxdecl.test.ts");
    assert_does_not_select("src/jsxdecl.jsx", "test/jsxdecl.test.ts");
}

#[test]
fn extensionless_import_keeps_the_edge_that_main_resolves_beside_the_jest_files() {
    assert_selects("src/jestjsx.ts", "test/jestjsx.test.ts");
    assert_selects("src/cjsts.ts", "test/cjsts.test.ts");
    assert_selects("src/cjstsx.tsx", "test/cjstsx.test.ts");
    assert_selects("src/cjsjsx.jsx", "test/cjsjsx.test.ts");
    assert_selects("src/ctstsx.tsx", "test/ctstsx.test.ts");
}

const JEST_CASES: [(&str, &str); 5] = [
    ("src/jestjsx.jsx", "test/jestjsx.test.ts"),
    ("src/cjsts.cjs", "test/cjsts.test.ts"),
    ("src/cjstsx.cjs", "test/cjstsx.test.ts"),
    ("src/cjsjsx.cjs", "test/cjsjsx.test.ts"),
    ("src/ctstsx.cts", "test/ctstsx.test.ts"),
];

#[test]
fn extensionless_import_selects_on_change_of_the_file_that_jest_loads() {
    for extra in [&[JEST_DEPENDENCY][..], &[JEST_CONFIG], &[JEST_KEY]] {
        for (changed, reader) in JEST_CASES {
            assert_selects_with(extra, changed, reader);
        }
    }
}

#[test]
fn extensionless_import_does_not_select_on_change_of_a_file_that_only_jest_loads_without_a_jest_signal(
) {
    for (changed, reader) in JEST_CASES {
        assert_does_not_select(changed, reader);
    }
}

#[test]
fn extensionless_import_keeps_the_edge_that_main_resolves_with_jest() {
    for extra in [&[JEST_DEPENDENCY][..], &[JEST_CONFIG]] {
        assert_selects_with(extra, "src/jestjsx.ts", "test/jestjsx.test.ts");
        assert_selects_with(extra, "src/cjsts.ts", "test/cjsts.test.ts");
        assert_selects_with(extra, "src/cjstsx.tsx", "test/cjstsx.test.ts");
        assert_selects_with(extra, "src/cjsjsx.jsx", "test/cjsjsx.test.ts");
        assert_selects_with(extra, "src/ctstsx.tsx", "test/ctstsx.test.ts");
    }
}

#[test]
fn stylesheet_edges_stay_beside_the_sibling_script_edge() {
    assert_selects("src/styled.css", "test/styled.test.ts");
    assert_selects("src/styled-base.css", "test/styled.test.ts");
    assert_selects("src/styled.ts", "test/styled.test.ts");
    assert_selects("src/styled.js", "test/styled.test.ts");
}

fn manifest_with(dependency: &str) -> String {
    format!(
        r#"{{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "devDependencies": {{ "{dependency}": "1.0.0" }} }}"#
    )
}

const RUNNER_DEPENDENCIES: [&str; 6] = [
    "react-scripts",
    "@nx/jest",
    "@swc/jest",
    "@angular-builders/jest",
    "@react-native/jest-preset",
    "@craco/craco",
];

#[test]
fn dependency_that_runs_jest_selects_on_change_of_the_file_that_jest_loads() {
    for dependency in RUNNER_DEPENDENCIES {
        let manifest = manifest_with(dependency);
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
    }
}

#[test]
fn dependency_that_runs_jest_keeps_the_edge_that_main_resolves() {
    for dependency in RUNNER_DEPENDENCIES {
        let manifest = manifest_with(dependency);
        let extra = [("package.json", manifest.as_str())];
        assert_selects_with(&extra, "src/jestjsx.ts", "test/jestjsx.test.ts");
        assert_selects_with(&extra, "src/cjsts.ts", "test/cjsts.test.ts");
        assert_selects_with(&extra, "src/ctstsx.tsx", "test/ctstsx.test.ts");
    }
}

#[test]
fn jest_order_adds_an_edge_beside_the_edge_of_the_tsconfig_paths_reducer() {
    let manifest = manifest_with("@swc/jest");
    let extra = [("package.json", manifest.as_str())];
    assert_selects_with(&extra, "src/jestpaths.ts", "test/jestpaths.test.ts");
    assert_selects_with(&extra, "src/jestpaths.jsx", "test/jestpaths.test.ts");
    assert_does_not_select("src/jestpaths.jsx", "test/jestpaths.test.ts");
}

#[test]
fn type_declarations_alone_do_not_turn_on_the_jest_order() {
    for dependency in ["@types/jest", "@types/mocha"] {
        let manifest = manifest_with(dependency);
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_does_not_select_with(&extra, changed, reader);
        }
        assert_selects_with(&extra, "src/jestjsx.ts", "test/jestjsx.test.ts");
    }
}

#[test]
fn lint_package_named_for_jest_keeps_the_jest_order_that_main_has() {
    for dependency in [
        "eslint-plugin-jest",
        "@acme/eslint-plugin-jest",
        "eslint-config-jest",
        "@acme/eslint-config-jest",
    ] {
        let manifest = manifest_with(dependency);
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
        assert_selects_with(&extra, "src/jestjsx.ts", "test/jestjsx.test.ts");
    }
}

#[test]
fn runner_outside_the_preset_list_beside_a_lint_plugin_keeps_the_jest_order() {
    for runner in [
        "@wordpress/scripts",
        "tsdx",
        "@nrwl/jest",
        "kcd-scripts",
        "@umijs/test",
        "aegir",
        "@shopify/cli-kit",
    ] {
        let manifest = format!(
            r#"{{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "scripts": {{ "test": "run" }}, "devDependencies": {{ "{runner}": "1.0.0", "eslint-plugin-jest": "1.0.0" }} }}"#
        );
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
    }
}

#[test]
fn test_script_that_calls_jest_beside_a_lint_plugin_keeps_the_jest_order() {
    for (script, config) in [
        ("npx jest", None),
        (
            "npx jest -c jest-unit.config.js",
            Some(("jest-unit.config.js", "module.exports = {};\n")),
        ),
    ] {
        let manifest = format!(
            r#"{{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "scripts": {{ "test": "{script}" }}, "devDependencies": {{ "eslint-plugin-jest": "1.0.0" }} }}"#
        );
        let mut extra = vec![("package.json", manifest.as_str())];
        extra.extend(config);
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
    }
}

#[test]
fn lint_config_named_for_jest_beside_a_json_jest_config_keeps_the_jest_order() {
    let manifest = manifest_with("eslint-config-jest");
    let extra = [
        ("package.json", manifest.as_str()),
        ("test/jest-e2e.json", "{}\n"),
    ];
    for (changed, reader) in JEST_CASES {
        assert_selects_with(&extra, changed, reader);
    }
}

#[test]
fn transformer_named_for_jest_turns_on_the_jest_order() {
    for dependency in [
        "ts-jest",
        "babel-jest",
        "@vue/vue3-jest",
        "jest-environment-jsdom",
    ] {
        let manifest = manifest_with(dependency);
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
    }
}

#[test]
fn manifest_with_a_byte_order_mark_turns_on_the_jest_order() {
    for manifest in [
        format!("\u{feff}{}", JEST_DEPENDENCY.1),
        format!("\u{feff}{}", JEST_KEY.1),
    ] {
        let extra = [("package.json", manifest.as_str())];
        for (changed, reader) in JEST_CASES {
            assert_selects_with(&extra, changed, reader);
        }
        assert_selects_with(&extra, "src/jestjsx.ts", "test/jestjsx.test.ts");
    }
}

#[test]
fn lint_plugin_for_jest_beside_jest_keeps_the_jest_order() {
    let manifest = r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"], "devDependencies": { "eslint-plugin-jest": "1.0.0", "jest": "30.0.0" } }"#;
    let extra = [("package.json", manifest)];
    for (changed, reader) in JEST_CASES {
        assert_selects_with(&extra, changed, reader);
    }
}
