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
    let root = repository.path();
    git(root, &["init", "--quiet"]);
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "one"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .arg("--no-cache")
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn affected(root: &Path, changed: &str, task: Option<&str>) -> Vec<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    let mut files: Vec<String> = soll(root, &args)["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort();
    files
}

const TASKS: [Option<&str>; 2] = [None, Some("test")];

const TEST_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";
const IMPORTING_TEST: &str =
    "import { it } from \"vitest\";\nimport { helper } from \"../lib/helper\";\nit(\"a\", () => helper());\n";
const IMPORT_VITEST: &str = "import { defineConfig } from \"vitest/config\";\n";

struct Form {
    config: String,
    extra: Vec<(&'static str, String)>,
    matched: &'static str,
    setup: &'static str,
    constant_module: Option<&'static str>,
}

fn plant(form: &Form) -> TempDir {
    let mut files: Vec<(&str, &str)> = vec![
        ("package.json", "{\"name\":\"r\"}\n"),
        ("lib/helper.ts", "export const helper = () => 1;\n"),
        ("src/x.test.ts", TEST_FILE),
        (form.matched, IMPORTING_TEST),
        (form.setup, "export const setup = 1;\n"),
        ("vitest.config.ts", &form.config),
    ];
    for (path, content) in &form.extra {
        files.push((path, content));
    }
    repository(&files)
}

fn missing_for(form: &Form) -> Vec<String> {
    let repository = plant(form);
    let root = repository.path();
    let mut changes = vec![
        ("imported by the test", "lib/helper.ts"),
        ("matched by the element", form.matched),
        ("setup", form.setup),
        ("config", "vitest.config.ts"),
    ];
    if let Some(module) = form.constant_module {
        changes.push(("constant module", module));
    }
    let mut missing = Vec::new();
    for (label, changed) in changes {
        for task in TASKS {
            let selected = affected(root, changed, task);
            if !selected.iter().any(|file| file == form.matched) {
                missing.push(format!(
                    "{label} ({changed}) task {task:?}: {} missing from {selected:?}",
                    form.matched
                ));
            }
        }
    }
    missing
}

fn config(prelude: &str, test_body: &str) -> String {
    format!("{IMPORT_VITEST}{prelude}export default defineConfig({{ test: {{ {test_body} }} }});\n")
}

fn form(prelude: &str, test_body: &str, extra: Vec<(&'static str, String)>) -> Form {
    Form {
        config: config(prelude, test_body),
        extra,
        matched: "scene/a.check.ts",
        setup: "setup.ts",
        constant_module: None,
    }
}

fn assert_nothing_lost(form: &Form) {
    let missing = missing_for(form);
    assert!(missing.is_empty(), "{missing:#?}");
}

const SETUP: &str = "setupFiles: [\"./setup.ts\"]";

#[test]
fn include_variable_in_the_same_file_keeps_its_tests() {
    assert_nothing_lost(&form(
        "const LIST = [\"scene/**/*.check.ts\"];\n",
        &format!("include: LIST, {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_variable_inside_a_project_keeps_its_tests() {
    let mut planted = form("const LIST = [\"scene/**/*.check.ts\"];\n", "", vec![]);
    planted.config = format!(
        "{IMPORT_VITEST}const LIST = [\"scene/**/*.check.ts\"];\nexport default defineConfig({{ test: {{ projects: [{{ test: {{ name: \"scene\", include: LIST, {SETUP} }} }}] }} }});\n"
    );
    assert_nothing_lost(&planted);
}

#[test]
fn include_variable_from_a_relative_module_keeps_its_tests() {
    let mut planted = form(
        "import { LIST } from \"./consts\";\n",
        &format!("include: LIST, {SETUP}"),
        vec![(
            "consts.ts",
            "export const LIST = [\"scene/**/*.check.ts\"];\n".to_string(),
        )],
    );
    planted.constant_module = Some("consts.ts");
    assert_nothing_lost(&planted);
}

#[test]
fn include_spread_of_a_constant_keeps_its_tests() {
    assert_nothing_lost(&form(
        "const EXTRA = [\"scene/**/*.check.ts\"];\n",
        &format!("include: [\"test/**/*.db.test.ts\", ...EXTRA], {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_constant_element_keeps_its_tests() {
    assert_nothing_lost(&form(
        "const CONST_NAME = \"scene/**/*.check.ts\";\n",
        &format!("include: [CONST_NAME], {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_constant_element_from_a_relative_module_keeps_its_tests() {
    let mut planted = form(
        "import { CONST_NAME } from \"./consts\";\n",
        &format!("include: [\"test/**/*.db.test.ts\", CONST_NAME], {SETUP}"),
        vec![(
            "consts.ts",
            "export const CONST_NAME = \"scene/**/*.check.ts\";\n".to_string(),
        )],
    );
    planted.constant_module = Some("consts.ts");
    assert_nothing_lost(&planted);
}

#[test]
fn include_spread_from_a_relative_module_keeps_its_tests() {
    let mut planted = form(
        "import { EXTRA } from \"./consts\";\n",
        &format!("include: [\"test/**/*.db.test.ts\", ...EXTRA], {SETUP}"),
        vec![(
            "consts.ts",
            "export const EXTRA = [\"scene/**/*.check.ts\"];\n".to_string(),
        )],
    );
    planted.constant_module = Some("consts.ts");
    assert_nothing_lost(&planted);
}

#[test]
fn literal_include_selects_only_its_own_pattern() {
    let planted = form(
        "",
        &format!("include: [\"scene/**/*.check.ts\"], {SETUP}"),
        vec![],
    );
    assert_nothing_lost(&planted);
}

#[test]
fn alias_import_of_a_test_keeps_its_edge_next_to_the_config_edge() {
    let mut planted = form("", "", vec![]);
    planted.config = format!(
        "{IMPORT_VITEST}const LIST = [\"scene/**/*.check.ts\"];\nexport default defineConfig({{ resolve: {{ alias: {{ \"@lib\": \"./lib\" }} }}, test: {{ include: LIST, {SETUP} }} }});\n"
    );
    planted.extra = vec![(
        "scene/b.check.ts",
        "import { helper } from \"@lib/helper\";\nhelper();\n".to_string(),
    )];
    let repository = plant(&planted);
    let root = repository.path();
    for task in TASKS {
        let selected = affected(root, "lib/helper.ts", task);
        assert!(
            selected.iter().any(|file| file == "scene/b.check.ts"),
            "task {task:?}: alias import edge lost: {selected:?}"
        );
        let selected = affected(root, "setup.ts", task);
        for expected in ["scene/a.check.ts", "scene/b.check.ts"] {
            assert!(
                selected.iter().any(|file| file == expected),
                "task {task:?}: {expected} missing from {selected:?}"
            );
        }
    }
}

const FLAG: &str = "const FLAG = process.env.RUN_SCENES === \"1\";\n";

#[test]
fn include_ternary_keeps_the_tests_of_the_first_branch() {
    assert_nothing_lost(&form(
        FLAG,
        &format!("include: FLAG ? [\"scene/**/*.check.ts\"] : [\"other/**/*.alt.ts\"], {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_ternary_keeps_the_tests_of_the_second_branch() {
    assert_nothing_lost(&form(
        FLAG,
        &format!("include: FLAG ? [\"other/**/*.alt.ts\"] : [\"scene/**/*.check.ts\"], {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_ternary_of_constants_keeps_the_tests_of_both_branches() {
    let prelude = format!(
        "{FLAG}const ALT = [\"other/**/*.alt.ts\"];\nconst SCENES = [\"scene/**/*.check.ts\"];\n"
    );
    assert_nothing_lost(&form(
        &prelude,
        &format!("include: FLAG ? ALT : SCENES, {SETUP}"),
        vec![],
    ));
}

#[test]
fn include_ternary_with_an_imported_branch_keeps_its_tests() {
    let mut planted = form(
        &format!("{FLAG}import {{ SCENES }} from \"./consts\";\n"),
        &format!("include: FLAG ? [\"other/**/*.alt.ts\"] : SCENES, {SETUP}"),
        vec![(
            "consts.ts",
            "export const SCENES = [\"scene/**/*.check.ts\"];\n".to_string(),
        )],
    );
    planted.constant_module = Some("consts.ts");
    assert_nothing_lost(&planted);
}
