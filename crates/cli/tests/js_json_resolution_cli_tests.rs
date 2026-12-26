use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use tempfile::TempDir;

const FILES: &[(&str, &str)] = &[
    (
        "package.json",
        r##"{
            "name": "app",
            "private": true,
            "imports": {
                "#exact": "./lib/exact.js",
                "#noext": "./lib/noext",
                "#dir": "./lib/dir",
                "#json": "./lib/data.json",
                "#jsx": "./lib/comp.jsx",
                "#mjs": "./lib/esm.mjs",
                "#cjs": "./lib/common.cjs",
                "#star/*": "./lib/star/*"
            }
        }"##,
    ),
    (
        "tsconfig.json",
        r#"{ "compilerOptions": { "allowJs": true, "resolveJsonModule": true, "moduleResolution": "bundler", "module": "esnext" } }"#,
    ),
    (
        "vitest.config.ts",
        "export default { resolve: { alias: { '@app': 'src' } } };\n",
    ),
    ("lib/exact.js", "export const v = 1;\n"),
    ("lib/noext.js", "export const v = 1;\n"),
    ("lib/dir/index.js", "export const v = 1;\n"),
    ("lib/data.json", "{}\n"),
    ("lib/comp.jsx", "export const v = 1;\n"),
    ("lib/esm.mjs", "export const v = 1;\n"),
    ("lib/common.cjs", "module.exports = 1;\n"),
    ("lib/star/x.js", "export const v = 1;\n"),
    ("lib/unused.js", "export const v = 1;\n"),
    ("lib/unused.json", "{}\n"),
    ("other/noext.js", "export const v = 1;\n"),
    ("other/util.js", "export const v = 1;\n"),
    ("other/data.json", "{}\n"),
    ("src/util.js", "export const v = 1;\n"),
    ("src/data.json", "{}\n"),
    ("src/folder/index.js", "export const v = 1;\n"),
    ("src/folderjson/index.json", "{}\n"),
    ("src/comp.jsx", "export const v = 1;\n"),
    ("src/esm.mjs", "export const v = 1;\n"),
    ("src/both.ts", "export const v = 1;\n"),
    ("src/both.js", "export const v = 1;\n"),
    ("src/unused.js", "export const v = 1;\n"),
    ("rel/util.js", "export const v = 1;\n"),
    ("rel/data.json", "{}\n"),
    ("rel/lib/index.js", "export const v = 1;\n"),
    ("rel/libjson/index.json", "{}\n"),
    ("rel/pkg/package.json", r#"{ "main": "./dist/entry" }"#),
    ("rel/pkg/dist/entry.js", "module.exports = 1;\n"),
    ("rel/comp.jsx", "export const v = 1;\n"),
    ("rel/esm.mjs", "export const v = 1;\n"),
    ("rel/common.cjs", "module.exports = 1;\n"),
    ("rel/mod.mts", "export const v = 1;\n"),
    ("rel/real.js", "export const v = 1;\n"),
    ("rel/both.ts", "export const v = 1;\n"),
    ("rel/both.js", "export const v = 1;\n"),
    ("rel/unused.js", "export const v = 1;\n"),
    ("rel/unused.json", "{}\n"),
    ("rel/sibling/util.js", "export const v = 1;\n"),
    ("rel/sibling/data.json", "{}\n"),
    (
        "t/rel_util.test.ts",
        "import { v } from '../rel/util';\nv;\n",
    ),
    (
        "t/rel_util_js.test.js",
        "import { v } from '../rel/util';\nv;\n",
    ),
    (
        "t/rel_util_jsx.test.jsx",
        "import { v } from '../rel/util';\nv;\n",
    ),
    (
        "t/rel_util_tsx.test.tsx",
        "import { v } from '../rel/util';\nv;\n",
    ),
    (
        "t/rel_util_mjs.test.mjs",
        "import { v } from '../rel/util.js';\nv;\n",
    ),
    (
        "t/rel_util_cjs.test.cjs",
        "const { v } = require('../rel/util');\nv;\n",
    ),
    (
        "t/rel_json_import.test.ts",
        "import data from '../rel/data.json';\ndata;\n",
    ),
    (
        "t/rel_json_require.test.js",
        "const data = require('../rel/data');\ndata;\n",
    ),
    (
        "t/rel_json_import_noext.test.ts",
        "import data from '../rel/data';\ndata;\n",
    ),
    ("t/rel_lib.test.ts", "import { v } from '../rel/lib';\nv;\n"),
    (
        "t/rel_lib_js.test.js",
        "const { v } = require('../rel/lib');\nv;\n",
    ),
    (
        "t/rel_libjson.test.js",
        "const data = require('../rel/libjson');\ndata;\n",
    ),
    (
        "t/rel_pkg_main.test.js",
        "const value = require('../rel/pkg');\nvalue;\n",
    ),
    (
        "t/rel_jsx.test.tsx",
        "import { v } from '../rel/comp';\nv;\n",
    ),
    ("t/rel_mjs.test.js", "import { v } from '../rel/esm';\nv;\n"),
    (
        "t/rel_mjs_ext.test.ts",
        "import { v } from '../rel/esm.mjs';\nv;\n",
    ),
    (
        "t/rel_cjs_ext.test.ts",
        "import value from '../rel/common.cjs';\nvalue;\n",
    ),
    (
        "t/rel_mts.test.ts",
        "import { v } from '../rel/mod.mjs';\nv;\n",
    ),
    (
        "t/rel_real.test.ts",
        "import { v } from '../rel/real.js';\nv;\n",
    ),
    (
        "t/rel_both.test.ts",
        "import { v } from '../rel/both';\nv;\n",
    ),
    ("t/imp_exact.test.ts", "import { v } from '#exact';\nv;\n"),
    ("t/imp_noext.test.ts", "import { v } from '#noext';\nv;\n"),
    ("t/imp_dir.test.ts", "import { v } from '#dir';\nv;\n"),
    ("t/imp_json.test.ts", "import data from '#json';\ndata;\n"),
    ("t/imp_jsx.test.tsx", "import { v } from '#jsx';\nv;\n"),
    ("t/imp_mjs.test.mjs", "import { v } from '#mjs';\nv;\n"),
    (
        "t/imp_cjs.test.cjs",
        "const value = require('#cjs');\nvalue;\n",
    ),
    (
        "t/imp_star.test.ts",
        "import { v } from '#star/x.js';\nv;\n",
    ),
    (
        "t/alias_util.test.ts",
        "import { v } from '@app/util';\nv;\n",
    ),
    (
        "t/alias_util_js.test.js",
        "import { v } from '@app/util';\nv;\n",
    ),
    (
        "t/alias_util_jsx.test.jsx",
        "import { v } from '@app/util';\nv;\n",
    ),
    (
        "t/alias_util_ext.test.ts",
        "import { v } from '@app/util.js';\nv;\n",
    ),
    (
        "t/alias_data.test.ts",
        "import data from '@app/data.json';\ndata;\n",
    ),
    (
        "t/alias_data_noext.test.js",
        "const data = require('@app/data');\ndata;\n",
    ),
    (
        "t/alias_folder.test.ts",
        "import { v } from '@app/folder';\nv;\n",
    ),
    (
        "t/alias_folderjson.test.js",
        "const data = require('@app/folderjson');\ndata;\n",
    ),
    (
        "t/alias_jsx.test.tsx",
        "import { v } from '@app/comp';\nv;\n",
    ),
    (
        "t/alias_mjs.test.mjs",
        "import { v } from '@app/esm';\nv;\n",
    ),
    (
        "t/alias_both.test.ts",
        "import { v } from '@app/both';\nv;\n",
    ),
];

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

fn repository() -> &'static Path {
    static REPOSITORY: OnceLock<TempDir> = OnceLock::new();
    REPOSITORY
        .get_or_init(|| {
            let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
            let root = repository.path();
            for (path, content) in FILES {
                let file = root.join(path);
                std::fs::create_dir_all(file.parent().expect("a parent directory"))
                    .expect("directories");
                std::fs::write(file, content).expect("a fixture file");
            }
            git(root, &["init", "--quiet"]);
            git(root, &["add", "--all"]);
            git(root, &["commit", "--quiet", "-m", "fixture"]);
            repository
        })
        .path()
}

fn selected(changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(repository())
        .output()
        .expect("soll runs");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .filter(|path| path.contains(".test."))
        .map(str::to_owned)
        .collect()
}

fn assert_selects(changed: &str, tests: &[&str]) {
    let files = selected(changed);
    for test in tests {
        assert!(files.contains(*test), "{changed} selects {test}: {files:?}");
    }
}

fn assert_selects_only(changed: &str, tests: &[&str]) {
    let files = selected(changed);
    let expected: BTreeSet<String> = tests.iter().map(|test| (*test).to_owned()).collect();
    assert_eq!(files, expected, "{changed}");
}

#[test]
fn js_json_resolution_relative_extensionless_js_is_selected_for_every_importer_kind() {
    assert_selects(
        "rel/util.js",
        &[
            "t/rel_util.test.ts",
            "t/rel_util_js.test.js",
            "t/rel_util_jsx.test.jsx",
            "t/rel_util_tsx.test.tsx",
            "t/rel_util_mjs.test.mjs",
            "t/rel_util_cjs.test.cjs",
        ],
    );
}

#[test]
fn js_json_resolution_relative_explicit_js_extension_to_a_real_javascript_file_is_selected() {
    assert_selects("rel/real.js", &["t/rel_real.test.ts"]);
}

#[test]
fn js_json_resolution_relative_json_with_extension_is_selected() {
    assert_selects("rel/data.json", &["t/rel_json_import.test.ts"]);
}

#[test]
fn js_json_resolution_relative_extensionless_json_from_require_is_selected() {
    assert_selects("rel/data.json", &["t/rel_json_require.test.js"]);
}

#[test]
fn js_json_resolution_relative_extensionless_json_from_import_is_selected() {
    assert_selects("rel/data.json", &["t/rel_json_import_noext.test.ts"]);
}

#[test]
fn js_json_resolution_folder_import_to_index_js_is_selected() {
    assert_selects(
        "rel/lib/index.js",
        &["t/rel_lib.test.ts", "t/rel_lib_js.test.js"],
    );
}

#[test]
fn js_json_resolution_folder_import_to_index_json_is_selected() {
    assert_selects("rel/libjson/index.json", &["t/rel_libjson.test.js"]);
}

#[test]
fn js_json_resolution_folder_with_package_main_is_selected() {
    assert_selects("rel/pkg/dist/entry.js", &["t/rel_pkg_main.test.js"]);
}

#[test]
fn js_json_resolution_relative_module_extension_targets_are_selected() {
    assert_selects("rel/comp.jsx", &["t/rel_jsx.test.tsx"]);
    assert_selects("rel/esm.mjs", &["t/rel_mjs_ext.test.ts"]);
    assert_selects("rel/common.cjs", &["t/rel_cjs_ext.test.ts"]);
    assert_selects("rel/mod.mts", &["t/rel_mts.test.ts"]);
}

#[test]
fn js_json_resolution_relative_extensionless_mjs_target_is_selected() {
    assert_selects("rel/esm.mjs", &["t/rel_mjs.test.js"]);
}

#[test]
fn js_json_resolution_relative_typescript_file_wins_over_the_javascript_file() {
    assert_selects_only("rel/both.ts", &["t/rel_both.test.ts"]);
    assert_selects_only("rel/both.js", &[]);
}

#[test]
fn js_json_resolution_package_imports_exact_javascript_target_is_selected() {
    assert_selects("lib/exact.js", &["t/imp_exact.test.ts"]);
}

#[test]
fn js_json_resolution_package_imports_exact_json_target_is_selected() {
    assert_selects("lib/data.json", &["t/imp_json.test.ts"]);
}

#[test]
fn js_json_resolution_package_imports_module_extension_targets_are_selected() {
    assert_selects("lib/comp.jsx", &["t/imp_jsx.test.tsx"]);
    assert_selects("lib/esm.mjs", &["t/imp_mjs.test.mjs"]);
    assert_selects("lib/common.cjs", &["t/imp_cjs.test.cjs"]);
}

#[test]
fn js_json_resolution_package_imports_pattern_target_is_selected() {
    assert_selects("lib/star/x.js", &["t/imp_star.test.ts"]);
}

#[test]
fn js_json_resolution_package_imports_extensionless_target_is_selected() {
    assert_selects("lib/noext.js", &["t/imp_noext.test.ts"]);
}

#[test]
fn js_json_resolution_package_imports_folder_target_is_selected() {
    assert_selects("lib/dir/index.js", &["t/imp_dir.test.ts"]);
}

#[test]
fn js_json_resolution_alias_extensionless_javascript_target_is_selected_for_every_importer_kind() {
    assert_selects(
        "src/util.js",
        &[
            "t/alias_util.test.ts",
            "t/alias_util_js.test.js",
            "t/alias_util_jsx.test.jsx",
            "t/alias_util_ext.test.ts",
        ],
    );
}

#[test]
fn js_json_resolution_alias_json_target_is_selected() {
    assert_selects("src/data.json", &["t/alias_data.test.ts"]);
}

#[test]
fn js_json_resolution_alias_extensionless_json_target_is_selected() {
    assert_selects("src/data.json", &["t/alias_data_noext.test.js"]);
}

#[test]
fn js_json_resolution_alias_folder_to_index_js_is_selected() {
    assert_selects("src/folder/index.js", &["t/alias_folder.test.ts"]);
}

#[test]
fn js_json_resolution_alias_folder_to_index_json_is_selected() {
    assert_selects("src/folderjson/index.json", &["t/alias_folderjson.test.js"]);
}

#[test]
fn js_json_resolution_alias_module_extension_targets_are_selected() {
    assert_selects("src/comp.jsx", &["t/alias_jsx.test.tsx"]);
    assert_selects("src/esm.mjs", &["t/alias_mjs.test.mjs"]);
}

#[test]
fn js_json_resolution_alias_typescript_file_wins_over_the_javascript_file() {
    assert_selects_only("src/both.ts", &["t/alias_both.test.ts"]);
    assert_selects_only("src/both.js", &[]);
}

#[test]
fn js_json_resolution_control_unimported_javascript_and_json_files_select_nothing() {
    for changed in [
        "lib/unused.js",
        "lib/unused.json",
        "src/unused.js",
        "rel/unused.js",
        "rel/unused.json",
    ] {
        assert_selects_only(changed, &[]);
    }
}

#[test]
fn js_json_resolution_control_same_stem_in_another_folder_selects_nothing() {
    for changed in [
        "other/noext.js",
        "other/util.js",
        "other/data.json",
        "rel/sibling/util.js",
        "rel/sibling/data.json",
    ] {
        assert_selects_only(changed, &[]);
    }
}
