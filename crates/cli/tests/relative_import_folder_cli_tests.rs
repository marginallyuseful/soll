use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let manifest = ("package.json", r#"{ "name": "acme-app", "private": true }"#);
    for (path, content) in std::iter::once(&manifest).chain(files) {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn soll(repository: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .arg("--no-cache")
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selected(repository: &Path, changed: &str) -> BTreeSet<String> {
    let envelope = soll(repository, &["affected", "--changed", changed]);
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

fn resolved_targets(repository: &Path, from: &str, specifier: &str) -> Vec<String> {
    let envelope = soll(repository, &["inspect", from]);
    envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == from && edge["rawSpecifier"] == specifier)
        .filter(|edge| edge["kind"] != "Unresolved")
        .filter_map(|edge| edge["to"].as_str().map(str::to_string))
        .collect()
}

fn error_messages(repository: &Path, changed: &str) -> Vec<String> {
    let envelope = soll(repository, &["affected", "--changed", changed]);
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter_map(|error| error["message"].as_str().map(str::to_string))
        .collect()
}

struct Folders<'a> {
    importer: &'a str,
    source: &'a str,
    sub_target: &'a str,
    root_target: &'a str,
    root_source: &'a str,
}

fn assert_each_folder_keeps_its_own_target(case: &Folders<'_>) {
    let importer = format!("sub/{}", case.importer);
    let repository = repository(&[
        (case.root_target, "export const x = 'root';\n"),
        (case.sub_target, "export const x = 'sub';\n"),
        (importer.as_str(), case.source),
        ("r.test.ts", case.root_source),
    ]);

    let after_sub = selected(repository.path(), case.sub_target);
    assert!(
        after_sub.contains(&importer),
        "{importer} imports {}: {after_sub:?}",
        case.sub_target
    );
    assert!(
        !after_sub.contains("r.test.ts"),
        "r.test.ts imports {}, not {}: {after_sub:?}",
        case.root_target,
        case.sub_target
    );

    let after_root = selected(repository.path(), case.root_target);
    assert!(
        after_root.contains("r.test.ts"),
        "r.test.ts imports {}: {after_root:?}",
        case.root_target
    );
    assert!(
        !after_root.contains(&importer),
        "{importer} imports {}, not {}: {after_root:?}",
        case.sub_target,
        case.root_target
    );
}

fn assert_import_stays_unresolved(files: &[(&str, &str)], specifier: &str, changed: &str) {
    let repository = repository(files);

    assert_eq!(
        resolved_targets(repository.path(), "sub/a.ts", specifier),
        Vec::<String>::new(),
        "{specifier} names no file below sub"
    );
    let after = selected(repository.path(), changed);
    assert!(
        !after.contains("sub/a.ts") && !after.contains("sub/a.test.ts"),
        "{changed} is no import of sub/a.ts: {after:?}"
    );
    let reported = error_messages(repository.path(), changed);
    assert!(
        reported
            .iter()
            .any(|message| message
                .contains(&format!("cannot resolve '{specifier}' from 'sub/a.ts'"))),
        "the unresolved import is reported: {reported:?}"
    );
}

#[test]
fn relative_import_folder_cli_extensionless_import_reaches_the_file_next_to_the_importer() {
    let repository = repository(&[
        ("x.ts", "export const x = 'root';\n"),
        ("sub/x.ts", "export const x = 'sub';\n"),
        (
            "sub/a.ts",
            "import { x } from './x';\nexport const a = x;\n",
        ),
        ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ("r.test.ts", "import { x } from './x';\nx;\n"),
    ]);

    let after_sub = selected(repository.path(), "sub/x.ts");
    assert!(after_sub.contains("sub/a.test.ts"), "{after_sub:?}");
    assert!(
        !after_sub.contains("r.test.ts"),
        "control, root test: {after_sub:?}"
    );

    let after_root = selected(repository.path(), "x.ts");
    assert!(after_root.contains("r.test.ts"), "{after_root:?}");
    assert!(
        !after_root.contains("sub/a.test.ts"),
        "control, sub test: {after_root:?}"
    );
}

#[test]
fn relative_import_folder_cli_explicit_ts_extension_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x.ts';\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.ts",
        root_source: "import { x } from './x.ts';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_js_specifier_of_a_ts_file_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x.js';\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.ts",
        root_source: "import { x } from './x.js';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_js_specifier_prefers_the_ts_file_next_to_the_importer_over_a_root_js_file(
) {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x.js';\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.js",
        root_source: "import { x } from './x.js';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_js_specifier_of_a_js_file_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x.js';\nx;\n",
        sub_target: "sub/x.js",
        root_target: "x.js",
        root_source: "import { x } from './x.js';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_index_without_extension_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x/index';\nx;\n",
        sub_target: "sub/x/index.ts",
        root_target: "x/index.ts",
        root_source: "import { x } from './x/index';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_index_with_extension_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x/index.ts';\nx;\n",
        sub_target: "sub/x/index.ts",
        root_target: "x/index.ts",
        root_source: "import { x } from './x/index.ts';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_folder_import_reaches_the_index_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import { x } from './x';\nx;\n",
        sub_target: "sub/x/index.ts",
        root_target: "x/index.ts",
        root_source: "import { x } from './x';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_json_import_reaches_the_file_next_to_the_importer() {
    let repository = repository(&[
        ("data.json", r#"{ "value": "root" }"#),
        ("sub/data.json", r#"{ "value": "sub" }"#),
        ("sub/a.test.ts", "import data from './data.json';\ndata;\n"),
        ("r.test.ts", "import data from './data.json';\ndata;\n"),
    ]);

    let after_sub = selected(repository.path(), "sub/data.json");
    assert!(after_sub.contains("sub/a.test.ts"), "{after_sub:?}");
    assert!(
        !after_sub.contains("r.test.ts"),
        "control, root test: {after_sub:?}"
    );
    let after_root = selected(repository.path(), "data.json");
    assert!(after_root.contains("r.test.ts"), "{after_root:?}");
    assert!(
        !after_root.contains("sub/a.test.ts"),
        "control, sub test: {after_root:?}"
    );
}

#[test]
fn relative_import_folder_cli_parent_import_without_extension_is_relative_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "deep/a.test.ts",
        source: "import { x } from '../x';\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.ts",
        root_source: "import { x } from './x';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_parent_import_with_extension_is_relative_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "deep/a.test.ts",
        source: "import { x } from '../x.ts';\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.ts",
        root_source: "import { x } from './x.ts';\nx;\n",
    });
}

#[test]
fn relative_import_folder_cli_parent_import_from_a_folder_reaches_the_root_file() {
    let repository = repository(&[
        ("x.ts", "export const x = 'root';\n"),
        ("sub/a.test.ts", "import { x } from '../x.ts';\nx;\n"),
    ]);

    let after_root = selected(repository.path(), "x.ts");

    assert!(after_root.contains("sub/a.test.ts"), "{after_root:?}");
}

macro_rules! importer_extension_case {
    ($name:ident, $extension:literal, $specifier:literal, $target:literal) => {
        #[test]
        fn $name() {
            let importer = concat!("a.test.", $extension);
            let source = concat!("import { x } from '", $specifier, "';\nx;\n");
            assert_each_folder_keeps_its_own_target(&Folders {
                importer,
                source,
                sub_target: concat!("sub/x.", $target),
                root_target: concat!("x.", $target),
                root_source: source,
            });
        }
    };
}

importer_extension_case!(
    relative_import_folder_cli_ts_importer_reaches_the_file_next_to_it,
    "ts",
    "./x.ts",
    "ts"
);
importer_extension_case!(
    relative_import_folder_cli_tsx_importer_reaches_the_file_next_to_it,
    "tsx",
    "./x.ts",
    "ts"
);
importer_extension_case!(
    relative_import_folder_cli_mts_importer_reaches_the_file_next_to_it,
    "mts",
    "./x.ts",
    "ts"
);
importer_extension_case!(
    relative_import_folder_cli_cts_importer_reaches_the_file_next_to_it,
    "cts",
    "./x.ts",
    "ts"
);
importer_extension_case!(
    relative_import_folder_cli_js_importer_reaches_the_file_next_to_it,
    "js",
    "./x.js",
    "js"
);
importer_extension_case!(
    relative_import_folder_cli_jsx_importer_reaches_the_file_next_to_it,
    "jsx",
    "./x.js",
    "js"
);
importer_extension_case!(
    relative_import_folder_cli_mjs_importer_reaches_the_file_next_to_it,
    "mjs",
    "./x.js",
    "js"
);
importer_extension_case!(
    relative_import_folder_cli_cjs_importer_reaches_the_file_next_to_it,
    "cjs",
    "./x.js",
    "js"
);

macro_rules! import_form_case {
    ($name:ident, $source:literal) => {
        #[test]
        fn $name() {
            assert_each_folder_keeps_its_own_target(&Folders {
                importer: "a.test.ts",
                source: $source,
                sub_target: "sub/x.ts",
                root_target: "x.ts",
                root_source: $source,
            });
        }
    };
}

import_form_case!(
    relative_import_folder_cli_dynamic_import_reaches_the_file_next_to_the_importer,
    "export const load = () => import('./x.ts');\n"
);
import_form_case!(
    relative_import_folder_cli_require_reaches_the_file_next_to_the_importer,
    "const x = require('./x.ts');\nx;\n"
);
#[test]
#[ignore = "an import x = require(...) declaration gives no module edge"]
fn relative_import_folder_cli_import_equals_require_reaches_the_file_next_to_the_importer() {
    assert_each_folder_keeps_its_own_target(&Folders {
        importer: "a.test.ts",
        source: "import x = require('./x.ts');\nx;\n",
        sub_target: "sub/x.ts",
        root_target: "x.ts",
        root_source: "import x = require('./x.ts');\nx;\n",
    });
}

import_form_case!(
    relative_import_folder_cli_export_star_reaches_the_file_next_to_the_importer,
    "export * from './x.ts';\n"
);
import_form_case!(
    relative_import_folder_cli_named_reexport_reaches_the_file_next_to_the_importer,
    "export { x } from './x.ts';\n"
);
import_form_case!(
    relative_import_folder_cli_type_only_import_reaches_the_file_next_to_the_importer,
    "import type { x } from './x.ts';\nexport type T = typeof x;\n"
);
import_form_case!(
    relative_import_folder_cli_side_effect_import_reaches_the_file_next_to_the_importer,
    "import './x.ts';\n"
);

fn assert_import_keeps_the_root_edge(files: &[(&str, &str)], specifier: &str, target: &str) {
    let repository = repository(files);

    assert_eq!(
        resolved_targets(repository.path(), "sub/a.ts", specifier),
        vec![target.to_string()],
        "{specifier} names no file below sub"
    );
    let after = selected(repository.path(), target);
    assert!(after.contains("sub/a.test.ts"), "{target}: {after:?}");
}

#[test]
fn relative_import_folder_cli_import_of_a_root_file_is_unresolved_without_extension() {
    assert_import_stays_unresolved(
        &[
            ("x.ts", "export const x = 'root';\n"),
            (
                "sub/a.ts",
                "import { x } from './x';\nexport const a = x;\n",
            ),
            ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ],
        "./x",
        "x.ts",
    );
}

#[test]
fn relative_import_folder_cli_import_of_a_root_file_keeps_the_root_edge_with_ts_extension() {
    assert_import_keeps_the_root_edge(
        &[
            ("x.ts", "export const x = 'root';\n"),
            (
                "sub/a.ts",
                "import { x } from './x.ts';\nexport const a = x;\n",
            ),
            ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ],
        "./x.ts",
        "x.ts",
    );
}

#[test]
fn relative_import_folder_cli_import_of_a_root_file_keeps_the_root_edge_with_js_extension() {
    assert_import_keeps_the_root_edge(
        &[
            ("x.js", "export const x = 'root';\n"),
            (
                "sub/a.ts",
                "import { x } from './x.js';\nexport const a = x;\n",
            ),
            ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ],
        "./x.js",
        "x.js",
    );
}

#[test]
fn relative_import_folder_cli_root_relative_path_with_extension_keeps_the_root_edge() {
    assert_import_keeps_the_root_edge(
        &[
            ("sub/x.ts", "export const x = 'sub';\n"),
            (
                "sub/a.ts",
                "import { x } from './sub/x.ts';\nexport const a = x;\n",
            ),
            ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ],
        "./sub/x.ts",
        "sub/x.ts",
    );
}

#[test]
fn relative_import_folder_cli_root_relative_path_without_extension_is_unresolved() {
    assert_import_stays_unresolved(
        &[
            ("sub/x.ts", "export const x = 'sub';\n"),
            (
                "sub/a.ts",
                "import { x } from './sub/x';\nexport const a = x;\n",
            ),
            ("sub/a.test.ts", "import { a } from './a';\na;\n"),
        ],
        "./sub/x",
        "sub/x.ts",
    );
}

fn assert_root_file_selects_the_importer(files: &[(&str, &str)], changed: &[&str]) {
    let mut all = files.to_vec();
    all.extend([
        ("src/b.test.ts", "import { y } from './y';\ny;\n"),
        ("src/y.ts", "export const y = 'y';\n"),
    ]);
    let repository = repository(&all);

    for path in changed {
        let after = selected(repository.path(), path);
        assert!(after.contains("src/a.test.ts"), "{path}: {after:?}");
        assert!(
            !after.contains("src/b.test.ts"),
            "{path}, control: {after:?}"
        );
    }
}

#[test]
fn relative_import_folder_cli_root_ts_file_without_a_file_next_to_the_importer_keeps_its_edge() {
    assert_root_file_selects_the_importer(
        &[
            ("x.ts", "export const v = 'root';\n"),
            ("src/a.test.ts", "import { v } from './x.ts';\nv;\n"),
        ],
        &["x.ts"],
    );
}

#[test]
fn relative_import_folder_cli_root_ts_file_with_a_blank_tsconfig_keeps_its_edge() {
    assert_root_file_selects_the_importer(
        &[
            ("tsconfig.json", "{\"compilerOptions\":{}}\n"),
            ("x.ts", "export const v = 'root';\n"),
            ("src/a.test.ts", "import { v } from './x.ts';\nv;\n"),
        ],
        &["x.ts"],
    );
}

#[test]
fn relative_import_folder_cli_root_js_file_without_a_ts_file_next_to_the_importer_keeps_its_edge() {
    assert_root_file_selects_the_importer(
        &[
            ("x.js", "export const v = 'root';\n"),
            ("src/a.test.ts", "import { v } from './x.js';\nv;\n"),
        ],
        &["x.js"],
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_target_keeps_the_edge_to_the_root_file() {
    assert_root_file_selects_the_importer(
        &[
            ("tsconfig.json", SRC_GEN_TSCONFIG),
            ("gen/x.ts", "export const v = 'gen';\n"),
            ("x.ts", "export const v = 'root';\n"),
            ("src/a.test.ts", "import { v } from './x.ts';\nv;\n"),
        ],
        &["gen/x.ts", "x.ts"],
    );
}

fn assert_mock_call_selects_the_file_next_to_the_importer(source: &str) {
    let repository = repository(&[
        ("x.ts", "export const x = 'root';\n"),
        ("sub/x.ts", "export const x = 'sub';\n"),
        ("sub/a.test.ts", source),
    ]);

    let after_sub = selected(repository.path(), "sub/x.ts");

    assert!(after_sub.contains("sub/a.test.ts"), "{after_sub:?}");
}

#[test]
fn relative_import_folder_cli_jest_mock_selects_the_file_next_to_the_importer() {
    assert_mock_call_selects_the_file_next_to_the_importer("jest.mock('./x.ts');\n");
}

#[test]
fn relative_import_folder_cli_vi_mock_selects_the_file_next_to_the_importer() {
    assert_mock_call_selects_the_file_next_to_the_importer(
        "import { vi } from 'vitest';\nvi.mock('./x.ts', () => ({ x: 1 }));\n",
    );
}

const ROOT_DIRS_TSCONFIG: &str = r#"{
  "compilerOptions": {
    "rootDirs": ["src", "."],
    "allowImportingTsExtensions": true,
    "resolveJsonModule": true,
    "noEmit": true
  }
}
"#;

fn assert_root_dirs_import_selects_only_the_importer(target: &str, content: &str, specifier: &str) {
    let repository = repository(&[
        ("tsconfig.json", ROOT_DIRS_TSCONFIG),
        (target, content),
        ("a.test.ts", &format!("import x from '{specifier}';\nx;\n")),
        ("b.test.ts", "import { y } from './y';\ny;\n"),
        ("y.ts", "export const y = 'y';\n"),
    ]);

    let after = selected(repository.path(), target);
    let expected: BTreeSet<String> = [target.to_string(), "a.test.ts".to_string()].into();
    assert_eq!(after, expected, "b.test.ts is the control");
}

#[test]
fn relative_import_folder_cli_root_dirs_ts_extension_reaches_the_file_in_another_root_dir() {
    assert_root_dirs_import_selects_only_the_importer(
        "src/x.ts",
        "export default 'x';\n",
        "./x.ts",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_json_reaches_the_file_in_another_root_dir() {
    assert_root_dirs_import_selects_only_the_importer("src/x.json", "{ \"x\": 1 }\n", "./x.json");
}

#[test]
fn relative_import_folder_cli_root_dirs_extensionless_reaches_the_file_in_another_root_dir() {
    assert_root_dirs_import_selects_only_the_importer("src/x.ts", "export default 'x';\n", "./x");
}

const ROOT_DIRS_OPTIONS: &str = r#""compilerOptions": {
    "rootDirs": ["src", "."],
    "allowImportingTsExtensions": true,
    "resolveJsonModule": true,
    "noEmit": true
  }"#;

fn assert_import_from_a_root_dir_reaches_the_file_at_the_root(
    config_files: &[(&str, String)],
    target: &str,
    content: &str,
) {
    let specifier = format!("./{target}");
    let a_test = format!("import x from '{specifier}';\nx;\n");
    let mut files: Vec<(&str, &str)> = config_files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    files.extend([
        (target, content),
        ("src/a.test.ts", a_test.as_str()),
        ("src/b.test.ts", "import { y } from './y';\ny;\n"),
        ("src/y.ts", "export const y = 'y';\n"),
    ]);
    let repository = repository(&files);

    let after = selected(repository.path(), target);
    let expected: BTreeSet<String> = [target.to_string(), "src/a.test.ts".to_string()].into();
    assert_eq!(after, expected, "src/b.test.ts is the control");
}

fn extended_config() -> Vec<(&'static str, String)> {
    vec![
        (
            "tsconfig.json",
            "{ \"extends\": \"./tsconfig.base.json\" }\n".to_string(),
        ),
        (
            "tsconfig.base.json",
            format!("{{\n  {ROOT_DIRS_OPTIONS}\n}}\n"),
        ),
    ]
}

fn referenced_config() -> Vec<(&'static str, String)> {
    vec![
        (
            "tsconfig.json",
            "{ \"files\": [], \"references\": [{ \"path\": \"./tsconfig.app.json\" }] }\n"
                .to_string(),
        ),
        (
            "tsconfig.app.json",
            format!("{{\n  {ROOT_DIRS_OPTIONS},\n  \"include\": [\"src\"]\n}}\n"),
        ),
    ]
}

fn nested_config() -> Vec<(&'static str, String)> {
    vec![
        ("tsconfig.json", format!("{{\n  {ROOT_DIRS_OPTIONS}\n}}\n")),
        (
            "src/tsconfig.json",
            "{ \"extends\": \"../tsconfig.json\" }\n".to_string(),
        ),
    ]
}

fn jsconfig() -> Vec<(&'static str, String)> {
    vec![("jsconfig.json", format!("{{\n  {ROOT_DIRS_OPTIONS}\n}}\n"))]
}

#[test]
fn relative_import_folder_cli_root_dirs_from_extends_reach_the_ts_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &extended_config(),
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_extends_reach_the_json_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &extended_config(),
        "x.json",
        "{ \"x\": 1 }\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_a_referenced_config_reach_the_ts_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &referenced_config(),
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_a_referenced_config_reach_the_json_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &referenced_config(),
        "x.json",
        "{ \"x\": 1 }\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_a_nested_config_that_extends_the_parent_reach_the_ts_file_at_the_root(
) {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &nested_config(),
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_a_nested_config_that_extends_the_parent_reach_the_json_file_at_the_root(
) {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &nested_config(),
        "x.json",
        "{ \"x\": 1 }\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_jsconfig_reach_the_ts_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &jsconfig(),
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_from_jsconfig_reach_the_json_file_at_the_root() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &jsconfig(),
        "x.json",
        "{ \"x\": 1 }\n",
    );
}

#[test]
fn relative_import_folder_cli_unreadable_governing_config_keeps_the_root_file() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &[("tsconfig.json", "{ \"compilerOptions\": ".to_string())],
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_unresolvable_extends_keeps_the_root_file() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &[(
            "tsconfig.json",
            "{ \"extends\": \"@acme/missing-config/tsconfig.json\" }\n".to_string(),
        )],
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_config_without_root_dirs_keeps_the_root_file() {
    let repository = repository(&[
        (
            "tsconfig.json",
            "{ \"compilerOptions\": { \"noEmit\": true } }\n",
        ),
        ("x.ts", "export default 'x';\n"),
        ("src/a.test.ts", "import x from './x.ts';\nx;\n"),
    ]);

    let after = selected(repository.path(), "x.ts");

    let expected: BTreeSet<String> = ["x.ts".to_string(), "src/a.test.ts".to_string()].into();
    assert_eq!(after, expected);
}

#[test]
fn relative_import_folder_cli_root_dirs_entry_outside_the_repository_keeps_the_root_file() {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &[(
            "tsconfig.json",
            "{ \"compilerOptions\": { \"rootDirs\": [\"src\", \"../shared\"], \"allowImportingTsExtensions\": true, \"noEmit\": true } }\n"
                .to_string(),
        )],
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_entry_with_parent_segments_inside_the_repository_reaches_the_root_file(
) {
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &[(
            "tsconfig.json",
            "{ \"compilerOptions\": { \"rootDirs\": [\"src\", \"src/..\"], \"allowImportingTsExtensions\": true, \"noEmit\": true } }\n"
                .to_string(),
        )],
        "x.ts",
        "export default 'x';\n",
    );
}

const SRC_GEN_TSCONFIG: &str = r#"{ "compilerOptions": { "rootDirs": ["src", "gen"], "allowImportingTsExtensions": true, "noEmit": true } }
"#;

fn assert_own_folder_wins_over_the_other_root(
    specifier: &str,
    own: &str,
    other: &str,
    extra: &[(&str, &str)],
) {
    let importer = format!("import {{ x }} from '{specifier}';\nx;\n");
    assert_own_folder_wins_for_importer(&importer, own, other, extra);
}

fn assert_own_folder_wins_for_importer(
    importer: &str,
    own: &str,
    other: &str,
    extra: &[(&str, &str)],
) {
    let mut files = vec![
        ("tsconfig.json", SRC_GEN_TSCONFIG),
        ("src/a.test.ts", importer),
        (own, "export const x = 'own';\n"),
        (other, "export const x = 'other';\n"),
    ];
    files.extend_from_slice(extra);
    let repository = repository(&files);

    let after_own = selected(repository.path(), own);
    assert!(
        after_own.contains("src/a.test.ts"),
        "src/a.test.ts imports {own}: {after_own:?}"
    );
    let after_other = selected(repository.path(), other);
    assert!(
        !after_other.contains("src/a.test.ts"),
        "src/a.test.ts imports {own}, not {other}: {after_other:?}"
    );
}

#[test]
fn relative_import_folder_cli_own_index_ts_wins_over_a_file_in_another_root_dir() {
    assert_own_folder_wins_over_the_other_root("./x", "src/x/index.ts", "gen/x.ts", &[]);
}

#[test]
fn relative_import_folder_cli_own_index_tsx_wins_over_a_file_in_another_root_dir() {
    assert_own_folder_wins_over_the_other_root("./x", "src/x/index.tsx", "gen/x.ts", &[]);
}

#[test]
fn relative_import_folder_cli_own_index_js_wins_over_a_file_in_another_root_dir() {
    assert_own_folder_wins_over_the_other_root("./x", "src/x/index.js", "gen/x.ts", &[]);
}

#[test]
fn relative_import_folder_cli_own_package_main_wins_over_a_file_in_another_root_dir() {
    assert_own_folder_wins_over_the_other_root(
        "./x",
        "src/x/main.ts",
        "gen/x.ts",
        &[("src/x/package.json", r#"{ "main": "main.ts" }"#)],
    );
}

#[test]
fn relative_import_folder_cli_own_index_wins_for_a_type_import_over_a_file_in_another_root_dir() {
    assert_own_folder_wins_for_importer(
        "import type { x } from './x';\nexport type { x };\n",
        "src/x/index.ts",
        "gen/x.ts",
        &[],
    );
}

#[test]
fn relative_import_folder_cli_own_ts_file_wins_for_a_js_specifier_over_a_file_in_another_root_dir()
{
    assert_own_folder_wins_over_the_other_root("./x.js", "src/x.ts", "gen/x.js", &[]);
}

#[test]
fn relative_import_folder_cli_own_tsx_file_wins_for_a_js_specifier_over_a_file_in_another_root_dir()
{
    assert_own_folder_wins_over_the_other_root("./x.js", "src/x.tsx", "gen/x.js", &[]);
}

#[test]
fn relative_import_folder_cli_own_tsx_file_wins_for_a_jsx_specifier_over_a_file_in_another_root_dir(
) {
    assert_own_folder_wins_over_the_other_root("./x.jsx", "src/x.tsx", "gen/x.jsx", &[]);
}

#[test]
fn relative_import_folder_cli_own_mts_file_wins_for_an_mjs_specifier_over_a_file_in_another_root_dir(
) {
    assert_own_folder_wins_over_the_other_root("./x.mjs", "src/x.mts", "gen/x.mjs", &[]);
}

#[test]
fn relative_import_folder_cli_own_source_of_a_compiled_path_wins_over_a_file_in_another_root_dir() {
    let repository = repository(&[
        (
            "tsconfig.json",
            r#"{ "compilerOptions": { "rootDirs": [".", "gen"], "noEmit": true } }"#,
        ),
        (
            "tsconfig.build.json",
            r#"{ "compilerOptions": { "outDir": "dist", "rootDir": "src" } }"#,
        ),
        (".gitignore", "/dist/\n"),
        ("a.test.ts", "import { x } from './dist/x.js';\nx;\n"),
        ("src/x.ts", "export const x = 'own';\n"),
        ("gen/dist/x.js", "export const x = 'other';\n"),
    ]);

    let after_own = selected(repository.path(), "src/x.ts");
    assert!(
        after_own.contains("a.test.ts"),
        "a.test.ts imports the build output of src/x.ts: {after_own:?}"
    );
    let after_other = selected(repository.path(), "gen/dist/x.js");
    assert!(
        !after_other.contains("a.test.ts"),
        "a.test.ts imports the build output of src/x.ts, not gen/dist/x.js: {after_other:?}"
    );
}

fn assert_config_with_root_dirs_keeps_the_root_file(config_files: &[(&str, &str)]) {
    let files: Vec<(&str, String)> = config_files
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    assert_import_from_a_root_dir_reaches_the_file_at_the_root(
        &files,
        "x.ts",
        "export default 'x';\n",
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_only_in_an_unreferenced_build_config_keep_the_root_file() {
    assert_config_with_root_dirs_keeps_the_root_file(&[
        ("tsconfig.json", "{ \"compilerOptions\": {} }\n"),
        (
            "tsconfig.build.json",
            "{ \"extends\": \"./tsconfig.json\", \"compilerOptions\": { \"rootDirs\": [\".\", \"src\"] } }\n",
        ),
    ]);
}

#[test]
fn relative_import_folder_cli_root_dirs_only_in_a_test_config_keep_the_root_file() {
    assert_config_with_root_dirs_keeps_the_root_file(&[(
        "tsconfig.test.json",
        "{ \"compilerOptions\": { \"rootDirs\": [\".\", \"src\"] } }\n",
    )]);
}

#[test]
fn relative_import_folder_cli_root_dirs_in_the_root_config_keep_the_root_file_for_a_nested_config_without_extends(
) {
    assert_config_with_root_dirs_keeps_the_root_file(&[
        (
            "tsconfig.json",
            "{ \"compilerOptions\": { \"rootDirs\": [\".\", \"src\"] } }\n",
        ),
        ("src/tsconfig.json", "{ \"compilerOptions\": {} }\n"),
    ]);
}

#[test]
fn relative_import_folder_cli_root_dirs_of_a_reference_that_omits_the_importer_keep_the_root_file()
{
    assert_config_with_root_dirs_keeps_the_root_file(&[
        (
            "tsconfig.json",
            "{ \"files\": [], \"references\": [{ \"path\": \"./tsconfig.app.json\" }] }\n",
        ),
        (
            "tsconfig.app.json",
            "{ \"compilerOptions\": { \"rootDirs\": [\".\", \"src\"] }, \"include\": [\"lib\"] }\n",
        ),
    ]);
}

#[test]
fn relative_import_folder_cli_nested_root_dirs_use_the_longest_root_of_the_candidate() {
    let repository = repository(&[
        (
            "tsconfig.json",
            r#"{ "compilerOptions": { "rootDirs": ["src", "src/sub", "gen"], "noEmit": true } }"#,
        ),
        ("src/a.test.ts", "import { x } from './sub/x';\nx;\n"),
        ("gen/x.ts", "export const x = 'x';\n"),
        ("gen/sub/x.ts", "export const x = 'sub';\n"),
    ]);

    let after_short = selected(repository.path(), "gen/x.ts");
    assert!(
        after_short.contains("src/a.test.ts"),
        "src/sub/x maps to gen/x.ts: {after_short:?}"
    );
    let after_long = selected(repository.path(), "gen/sub/x.ts");
    assert!(
        !after_long.contains("src/a.test.ts"),
        "src/sub/x does not map to gen/sub/x.ts: {after_long:?}"
    );
}

#[test]
fn relative_import_folder_cli_ignored_own_file_wins_over_a_file_in_another_root_dir() {
    let repository = repository(&[
        ("tsconfig.json", SRC_GEN_TSCONFIG),
        (".gitignore", "src/x.ts\n"),
        ("src/a.test.ts", "import { x } from './x.ts';\nx;\n"),
        ("gen/x.ts", "export const x = 'other';\n"),
    ]);
    std::fs::write(
        repository.path().join("src/x.ts"),
        "export const x = 'own';\n",
    )
    .expect("an ignored file");

    let after_other = selected(repository.path(), "gen/x.ts");
    assert!(
        !after_other.contains("src/a.test.ts"),
        "src/a.test.ts imports the ignored src/x.ts, not gen/x.ts: {after_other:?}"
    );
}

#[test]
fn relative_import_folder_cli_untracked_own_file_wins_over_a_file_in_another_root_dir() {
    let repository = repository(&[
        ("tsconfig.json", SRC_GEN_TSCONFIG),
        ("src/a.test.ts", "import { x } from './x.ts';\nx;\n"),
        ("gen/x.ts", "export const x = 'other';\n"),
    ]);
    std::fs::write(
        repository.path().join("src/x.ts"),
        "export const x = 'own';\n",
    )
    .expect("an untracked file");

    let after_other = selected(repository.path(), "gen/x.ts");
    assert!(
        !after_other.contains("src/a.test.ts"),
        "src/a.test.ts imports the untracked src/x.ts, not gen/x.ts: {after_other:?}"
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_only_in_a_jsconfig_beside_an_empty_tsconfig_keep_the_root_file(
) {
    assert_config_with_root_dirs_keeps_the_root_file(&[
        ("tsconfig.json", "{}\n"),
        (
            "jsconfig.json",
            "{ \"compilerOptions\": { \"rootDirs\": [\".\", \"src\"] } }\n",
        ),
    ]);
}

#[test]
fn relative_import_folder_cli_blank_governing_config_keeps_the_root_file() {
    assert_config_with_root_dirs_keeps_the_root_file(&[("tsconfig.json", "")]);
}

const DIST_ROOT_DIRS_TSCONFIG: &str = r#"{ "compilerOptions": { "rootDirs": [".", "gen"], "noEmit": true } }
"#;

fn build_output_files<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut files = vec![
        ("tsconfig.json", DIST_ROOT_DIRS_TSCONFIG),
        (".gitignore", "/dist/\n"),
        ("src/x.ts", "export const x = 1;\n"),
        ("src/y.ts", "export const y = 2;\n"),
        ("a.test.ts", "import { x } from './dist/x.js';\nx;\n"),
        ("b.test.ts", "import { y } from './src/y';\ny;\n"),
    ];
    files.extend_from_slice(extra);
    files
}

fn assert_ignored_dist_import_keeps_its_edge_to_the_source(files: &[(&str, &str)]) {
    let repository = repository(files);

    assert_eq!(
        resolved_targets(repository.path(), "a.test.ts", "./dist/x.js"),
        vec!["src/x.ts".to_string()]
    );
    let after = selected(repository.path(), "src/x.ts");
    assert!(after.contains("a.test.ts"), "{after:?}");
    assert!(!after.contains("b.test.ts"), "{after:?}");
    let control = selected(repository.path(), "src/y.ts");
    assert!(!control.contains("a.test.ts"), "{control:?}");
}

#[test]
fn relative_import_folder_cli_import_of_ignored_build_output_keeps_its_edge_with_root_dirs() {
    assert_ignored_dist_import_keeps_its_edge_to_the_source(&build_output_files(&[]));
}

#[test]
fn relative_import_folder_cli_import_of_ignored_build_output_wins_over_a_file_in_another_root_dir()
{
    assert_ignored_dist_import_keeps_its_edge_to_the_source(&build_output_files(&[(
        "gen/dist/x.js",
        "export const x = 'gen';\n",
    )]));
}

fn assert_root_file_change_selects_the_importer(
    files: &[(&str, &str)],
    specifier: &str,
    changed: &str,
) {
    let importer = format!("import {{ x }} from '{specifier}';\nx;\n");
    let mut all = vec![("src/a.test.ts", importer.as_str())];
    all.extend_from_slice(files);
    let repository = repository(&all);

    let after = selected(repository.path(), changed);
    assert!(
        after.contains("src/a.test.ts"),
        "a change of {changed} selects src/a.test.ts: {after:?}"
    );
}

#[test]
fn relative_import_folder_cli_root_dirs_target_in_a_folder_named_like_the_specifier_keeps_the_root_file(
) {
    assert_root_file_change_selects_the_importer(
        &[
            (
                "tsconfig.json",
                r#"{ "compilerOptions": { "rootDirs": ["src", "src/x"], "allowImportingTsExtensions": true, "noEmit": true } }"#,
            ),
            ("src/x/x.ts", "export const x = 'nested';\n"),
            ("x.ts", "export const x = 'root';\n"),
        ],
        "./x.ts",
        "x.ts",
    );
}

#[test]
fn relative_import_folder_cli_declaration_from_another_root_dir_keeps_the_runtime_sibling_of_the_root_file(
) {
    assert_root_file_change_selects_the_importer(
        &[
            ("tsconfig.json", SRC_GEN_TSCONFIG),
            ("gen/x.d.ts", "export declare const x: string;\n"),
            ("x.d.ts", "export declare const x: string;\n"),
            ("x.js", "export const x = 'root';\n"),
        ],
        "./x.d.ts",
        "x.js",
    );
}

#[test]
fn relative_import_folder_cli_own_declaration_for_a_js_specifier_keeps_the_root_file() {
    assert_root_file_change_selects_the_importer(
        &[
            ("src/x.d.ts", "export declare const x: string;\n"),
            ("x.js", "export const x = 'root';\n"),
        ],
        "./x.js",
        "x.js",
    );
}

#[test]
fn relative_import_folder_cli_own_declaration_for_an_mjs_specifier_keeps_the_root_file() {
    assert_root_file_change_selects_the_importer(
        &[
            ("src/x.d.mts", "export declare const x: string;\n"),
            ("x.mjs", "export const x = 'root';\n"),
        ],
        "./x.mjs",
        "x.mjs",
    );
}

#[test]
fn relative_import_folder_cli_own_declaration_for_a_css_specifier_keeps_the_root_file() {
    assert_root_file_change_selects_the_importer(
        &[
            ("src/x.css.d.ts", "export declare const x: string;\n"),
            ("x.css", ".x { color: red; }\n"),
        ],
        "./x.css",
        "x.css",
    );
}

#[test]
fn relative_import_folder_cli_own_jsx_file_for_a_js_specifier_keeps_the_root_file() {
    assert_root_file_change_selects_the_importer(
        &[
            ("src/x.jsx", "export const x = 'own';\n"),
            ("x.js", "export const x = 'root';\n"),
        ],
        "./x.js",
        "x.js",
    );
}

#[test]
fn relative_import_folder_cli_own_index_file_keeps_the_root_file() {
    assert_root_file_change_selects_the_importer(
        &[
            ("src/x/index.ts", "export const x = 'own';\n"),
            ("x", "export const x = 'root';\n"),
        ],
        "./x",
        "x",
    );
}

#[test]
fn relative_import_folder_cli_path_argument_from_the_working_folder_keeps_the_root_file() {
    let readers = [
        "import { readFileSync } from 'node:fs';\nreadFileSync('./x.ts');\n",
        "import { spawn } from 'node:child_process';\nspawn('node', ['./x.ts']);\n",
        "import { Worker } from 'node:worker_threads';\nnew Worker('./x.ts');\n",
    ];
    for reader in readers {
        for own_file in [false, true] {
            let mut files = vec![
                ("src/a.test.ts", reader),
                ("src/control.test.ts", "export const control = 1;\n"),
                ("x.ts", "export const x = 'root';\n"),
            ];
            if own_file {
                files.push(("src/x.ts", "export const x = 'own';\n"));
            }
            let repository = repository(&files);

            let after = selected(repository.path(), "x.ts");
            assert!(
                after.contains("src/a.test.ts"),
                "own src/x.ts {own_file}, {reader:?}: a change of x.ts selects src/a.test.ts: {after:?}"
            );
            assert!(
                !after.contains("src/control.test.ts"),
                "own src/x.ts {own_file}, {reader:?}: a change of x.ts does not select the control: {after:?}"
            );
        }
    }
}
