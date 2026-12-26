use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const TASKS: [&[&str]; 2] = [&["--task", "test"], &[]];

fn workflow(run: &str, directory: Option<&str>) -> String {
    let mut text = String::from("on: push\njobs:\n  step:\n    runs-on: ubuntu-latest\n");
    text.push_str("    steps:\n      - run: |\n");
    for line in run.lines() {
        text.push_str(&format!("          {line}\n"));
    }
    if let Some(directory) = directory {
        text.push_str(&format!("        working-directory: {directory}\n"));
    }
    text
}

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
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

struct Outcome {
    selected: bool,
    jobs: Vec<String>,
    warnings: Vec<String>,
}

fn run_soll(repository: &Path, changed: &str, task: &[&str]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .args(task)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    assert_eq!(output.status.code(), Some(0), "task {task:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true);
    let entry = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW);
    let strings = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    Outcome {
        selected: entry.is_some(),
        jobs: strings(entry.and_then(|file| file["annotations"].get("gha.affected_jobs"))),
        warnings: envelope["warnings"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|warning| warning["message"].as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn outcomes(files: &[(&str, &str)], changed: &str) -> Vec<Outcome> {
    let repository = repository(files);
    TASKS
        .iter()
        .map(|task| run_soll(repository.path(), changed, task))
        .collect()
}

fn assert_no_warning(run: &str, directory: Option<&str>, others: &[(&str, &str)]) {
    let text = workflow(run, directory);
    let mut files = vec![(WORKFLOW, text.as_str())];
    files.extend_from_slice(others);
    for outcome in outcomes(&files, others[0].0) {
        assert!(outcome.warnings.is_empty(), "{run}: {:?}", outcome.warnings);
    }
}

fn assert_selects(run: &str, others: &[(&str, &str)], changed: &str, expected: bool) {
    let text = workflow(run, None);
    let mut files = vec![(WORKFLOW, text.as_str())];
    files.extend_from_slice(others);
    for outcome in outcomes(&files, changed) {
        assert_eq!(outcome.selected, expected, "{run}: changed {changed}");
        let jobs: Vec<String> = if expected {
            vec!["step".into()]
        } else {
            Vec::new()
        };
        assert_eq!(outcome.jobs, jobs, "{run}: changed {changed}");
    }
}

#[test]
fn the_value_of_the_o_option_of_a_shell_is_not_a_script() {
    for run in [
        "bash -o pipefail scripts/t.sh",
        "bash -euo pipefail scripts/t.sh",
        "sh -eo pipefail scripts/t.sh",
    ] {
        assert_no_warning(run, None, &[("scripts/t.sh", "exit 0\n")]);
        assert_selects(run, &[("scripts/t.sh", "exit 0\n")], "scripts/t.sh", true);
    }
}

#[test]
fn a_missing_script_after_the_o_option_still_warns() {
    let text = workflow("bash -euo pipefail scripts/absent.sh", None);
    let files = [(WORKFLOW, text.as_str()), ("scripts/t.sh", "exit 0\n")];
    for outcome in outcomes(&files, "scripts/t.sh") {
        assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
        assert!(outcome.warnings[0].contains("scripts/absent.sh"));
    }
}

#[test]
fn node_with_a_folder_runs_the_index_file() {
    let others = [("scripts/index.js", "export {};\n")];
    assert_no_warning("node scripts", None, &others);
    assert_selects("node scripts", &others, "scripts/index.js", true);
}

#[test]
fn node_without_an_extension_runs_the_file_with_the_extension() {
    let others = [("scripts/gen.js", "export {};\n")];
    assert_no_warning("node scripts/gen", None, &others);
    assert_selects("node scripts/gen", &others, "scripts/gen.js", true);
}

#[test]
fn the_literal_path_comes_before_the_extension() {
    let others = [
        ("scripts/gen", "console.log(1);\n"),
        ("scripts/gen.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen", &others, "scripts/gen", true);
    assert_selects("node scripts/gen", &others, "scripts/gen.js", false);
}

#[test]
fn the_extension_comes_before_the_folder_index() {
    let others = [
        ("scripts/gen.js", "export {};\n"),
        ("scripts/gen/index.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen", &others, "scripts/gen.js", true);
    assert_selects("node scripts/gen", &others, "scripts/gen/index.js", false);
}

#[test]
fn a_shell_script_without_an_extension_does_not_get_the_node_candidates() {
    let others = [("scripts/gen.js", "export {};\n")];
    assert_selects("bash scripts/gen", &others, "scripts/gen.js", false);
}

#[test]
fn a_matrix_directory_still_links_a_file_of_the_root() {
    let text = workflow("./build.sh", Some("${{ matrix.dir }}"));
    let files = [(WORKFLOW, text.as_str()), ("build.sh", "exit 0\n")];
    for outcome in outcomes(&files, "build.sh") {
        assert!(outcome.selected);
    }
}

#[test]
fn a_candidate_does_not_replace_the_literal_edge_of_main() {
    let others = [
        ("scripts/gen.js", "export {};\n"),
        ("scripts/gen.js.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen.js", &others, "scripts/gen.js", true);
    assert_selects("node scripts/gen.js", &others, "scripts/gen.js.js", false);
}

fn assert_warns(run: &str, directory: Option<&str>, others: &[(&str, &str)], expected: &[&str]) {
    let text = workflow(run, directory);
    let mut files = vec![(WORKFLOW, text.as_str())];
    files.extend_from_slice(others);
    for outcome in outcomes(&files, others[0].0) {
        assert_eq!(
            outcome.warnings.len(),
            expected.len(),
            "{run}: {:?}",
            outcome.warnings
        );
        for (warning, part) in outcome.warnings.iter().zip(expected) {
            assert!(warning.contains(part), "{run}: {warning} lacks {part}");
        }
    }
}

const JS: &str = "export {};\n";

#[test]
fn the_value_of_the_require_option_links_the_file_that_node_loads() {
    let others = [("scripts/setup.js", JS), ("x.js", JS)];
    for run in [
        "node -r ./scripts/setup x.js",
        "node --require ./scripts/setup.js x.js",
        "node -r ./scripts/../scripts/setup x.js",
    ] {
        assert_no_warning(run, None, &others);
        assert_selects(run, &others, "scripts/setup.js", true);
        assert_selects(run, &others, "x.js", true);
    }
}

#[test]
fn the_literal_file_of_the_require_option_comes_before_the_extension() {
    let others = [
        ("scripts/setup", "1\n"),
        ("scripts/setup.js", JS),
        ("x.js", JS),
    ];
    assert_selects(
        "node -r ./scripts/setup x.js",
        &others,
        "scripts/setup",
        true,
    );
    assert_selects(
        "node -r ./scripts/setup x.js",
        &others,
        "scripts/setup.js",
        false,
    );
}

#[test]
fn a_missing_file_of_the_require_option_warns() {
    let others = [("x.js", JS), ("scripts/other.js", JS)];
    for (run, name) in [
        ("node -r ./scripts/nope.js x.js", "scripts/nope.js"),
        ("node -r ./scripts/nope x.js", "scripts/nope"),
        ("node --require scripts/nope.js x.js", "scripts/nope.js"),
        ("node -r scripts/setup x.js", "scripts/setup"),
    ] {
        assert_warns(run, None, &others, &[name]);
    }
    let with_setup = [("scripts/setup.js", JS), ("x.js", JS)];
    assert_warns(
        "node -r ./scripts/setup.js scripts/nope.js",
        None,
        &with_setup,
        &["scripts/nope.js"],
    );
}

#[test]
fn a_package_name_after_the_require_option_is_not_a_file() {
    let others = [("x.js", JS), ("scripts/other.js", JS)];
    for run in [
        "node -r ts-node/register x.js",
        "node -r tsx x.js",
        "node --require @scope/pkg/register x.js",
    ] {
        assert_no_warning(run, None, &others);
        assert_selects(run, &others, "x.js", true);
    }
}

#[test]
fn a_file_after_the_test_option_warns_when_it_is_missing() {
    let others = [("scripts/other.js", JS)];
    assert_warns(
        "node --test scripts/nope.test.js",
        None,
        &others,
        &["scripts/nope.test.js"],
    );
    assert_warns(
        "node --test ./scripts/nope.test.js",
        None,
        &others,
        &["scripts/nope.test.js"],
    );
    assert_warns(
        "node --test --test-reporter spec scripts/nope.test.js",
        None,
        &others,
        &["scripts/nope.test.js"],
    );
    assert_warns(
        "node --test test",
        None,
        &[("test/a.test.js", JS)],
        &["test"],
    );
}

#[test]
fn a_file_after_the_test_option_is_linked() {
    let others = [("scripts/a.test.js", JS)];
    assert_no_warning("node --test scripts/a.test.js", None, &others);
    assert_selects(
        "node --test scripts/a.test.js",
        &others,
        "scripts/a.test.js",
        true,
    );
}

#[test]
fn node_with_a_folder_reads_the_main_field_of_the_package_file() {
    let others = [
        ("scripts/main.js", JS),
        ("scripts/index.js", JS),
        ("scripts/package.json", "{\"main\": \"main.js\"}\n"),
    ];
    assert_no_warning("node scripts", None, &others);
    assert_selects("node scripts", &others, "scripts/main.js", true);
    assert_selects("node scripts", &others, "scripts/index.js", false);
    let without_extension = [
        ("scripts/lib/main.js", JS),
        ("scripts/package.json", "{\"main\": \"./lib/main\"}\n"),
    ];
    assert_selects(
        "node scripts",
        &without_extension,
        "scripts/lib/main.js",
        true,
    );
}

#[test]
fn node_with_a_folder_falls_back_to_the_index_when_the_main_field_has_no_file() {
    let others = [
        ("scripts/index.js", JS),
        ("scripts/package.json", "{\"main\": \"nope.js\"}\n"),
    ];
    assert_selects("node scripts", &others, "scripts/index.js", true);
    let absent = [("scripts/package.json", "{\"main\": \"nope.js\"}\n")];
    assert_warns("node scripts", None, &absent, &["scripts"]);
}

#[test]
fn an_unknown_directory_gives_one_warning_for_the_step() {
    let others = [("scripts/other.sh", "exit 0\n")];
    for directory in [
        "${{ matrix.dir }}",
        "$SOMEDIR",
        "${{ github.workspace }}/packages/@s",
    ] {
        assert_warns(
            "bash scripts/nope.sh\nbash scripts/also-nope.sh",
            Some(directory),
            &others,
            &["working directory"],
        );
        assert_warns(
            "./build.sh",
            Some(directory),
            &others,
            &["working directory"],
        );
    }
}

#[test]
fn an_unknown_directory_gives_no_warning_when_the_file_is_linked() {
    let others = [("scripts/other.sh", "exit 0\n")];
    assert_no_warning("bash scripts/other.sh", Some("${{ matrix.dir }}"), &others);
}

#[test]
fn a_quoted_path_or_a_workspace_path_gets_the_node_candidates() {
    let others = [("scripts/gen.js", JS)];
    for run in [
        "node \"scripts/gen\"",
        "node 'scripts/gen'",
        "node \"$GITHUB_WORKSPACE/scripts/gen\"",
        "node $GITHUB_WORKSPACE/scripts/gen",
        "node \"./scripts/gen\"",
    ] {
        assert_selects(run, &others, "scripts/gen.js", true);
    }
}

#[test]
fn node_with_a_dot_runs_the_index_file_of_the_folder() {
    let others = [("index.js", JS)];
    assert_no_warning("node .", None, &others);
    assert_selects("node .", &others, "index.js", true);
    let text = workflow("node .", Some("scripts"));
    let files = [(WORKFLOW, text.as_str()), ("scripts/index.js", JS)];
    for outcome in outcomes(&files, "scripts/index.js") {
        assert!(outcome.selected);
    }
}

#[test]
fn the_value_of_an_import_or_loader_option_is_not_the_script() {
    let others = [("scripts/gen.js", JS), ("tsx.js", JS)];
    for run in [
        "node --import tsx scripts/gen",
        "node --loader ts-node/esm scripts/gen",
        "node --experimental-loader tsx scripts/gen",
        "node --test-reporter spec scripts/gen",
    ] {
        assert_no_warning(run, None, &others[..1]);
        assert_selects(run, &others, "scripts/gen.js", true);
        assert_selects(run, &others, "tsx.js", false);
    }
}

#[test]
fn a_file_value_of_an_import_option_links_and_warns() {
    let others = [("scripts/setup.mjs", JS), ("scripts/gen.js", JS)];
    assert_no_warning(
        "node --import ./scripts/setup.mjs scripts/gen",
        None,
        &others,
    );
    assert_selects(
        "node --import ./scripts/setup.mjs scripts/gen",
        &others,
        "scripts/setup.mjs",
        true,
    );
    assert_warns(
        "node --import ./scripts/nope.mjs scripts/gen",
        None,
        &others,
        &["scripts/nope.mjs"],
    );
    assert_warns("node --env-file .env scripts/gen", None, &others, &[".env"]);
}

#[test]
fn an_unknown_name_after_the_o_option_is_the_script() {
    let others = [("scripts/t.sh", "exit 0\n")];
    assert_warns(
        "bash -o scripts/nope.sh",
        None,
        &others,
        &["scripts/nope.sh"],
    );
    assert_warns("bash -o nope scripts/t.sh", None, &others, &["nope"]);
}

#[test]
fn a_literal_file_keeps_its_edge_when_siblings_with_other_extensions_exist() {
    let others = [
        ("scripts/m", JS),
        ("scripts/m.ts", "export default 1;\n"),
        ("scripts/m.js", JS),
    ];
    assert_selects("node scripts/m", &others, "scripts/m", true);
    assert_selects("node scripts/m", &others, "scripts/m.js", false);
    assert_selects("node scripts/m", &others, "scripts/m.ts", false);
}

const IMPORTS_DEP: &str = "import \"./dep.js\";\n";

#[test]
fn a_main_file_outside_the_folder_selects_the_job() {
    let others = [
        ("scripts/package.json", "{\"main\": \"../lib/x.js\"}\n"),
        ("lib/x.js", IMPORTS_DEP),
        ("lib/dep.js", JS),
    ];
    assert_no_warning("node scripts", None, &others);
    assert_selects("node scripts", &others, "lib/x.js", true);
}

#[test]
fn a_dependency_of_a_main_file_outside_the_folder_selects_the_job() {
    let others = [
        ("scripts/package.json", "{\"main\": \"../lib/x.js\"}\n"),
        ("lib/x.js", "import \"./dep.js\";\n"),
        ("lib/dep.js", JS),
    ];
    assert_selects("node scripts", &others, "lib/dep.js", true);
}

#[test]
fn the_main_file_of_the_root_selects_the_job_for_node_with_a_dot() {
    let others = [
        ("package.json", "{\"main\": \"src/main.js\"}\n"),
        ("src/main.js", "import \"./dep.js\";\n"),
        ("src/dep.js", JS),
        ("index.js", JS),
    ];
    assert_no_warning("node .", None, &others);
    assert_selects("node .", &others, "src/main.js", true);
    assert_selects("node .", &others, "src/dep.js", true);
    assert_selects("node .", &others, "index.js", false);
}

#[test]
fn a_literal_file_keeps_its_edge_when_the_folder_has_a_main_field() {
    let others = [
        ("scripts/x.js", JS),
        ("scripts/package.json", "{\"main\": \"../lib/x.js\"}\n"),
        ("lib/x.js", JS),
    ];
    assert_selects("node scripts/x.js", &others, "scripts/x.js", true);
    assert_selects("node scripts/x.js", &others, "lib/x.js", false);
}

#[test]
fn a_redirect_target_is_not_a_script() {
    let others = [("scripts/a.js", JS), ("scripts/out.js", JS)];
    for run in [
        "node --test scripts/a.js > t.log",
        "node --test scripts/a.js >t.log",
        "node --test scripts/a.js >> t.log",
        "node --test scripts/a.js 2> e.log",
        "node --test scripts/a.js 2>e.log",
        "node --test scripts/a.js > t.log 2>&1",
        "node --test scripts/a.js &> t.log",
        "node --test scripts/a.js > t.log 2> e.log",
    ] {
        assert_no_warning(run, None, &others);
    }
    assert_selects(
        "node --test scripts/a.js > scripts/out.js",
        &others,
        "scripts/out.js",
        true,
    );
    assert_selects(
        "node --test scripts/a.js > t.log",
        &others,
        "scripts/a.js",
        true,
    );
}

#[test]
fn a_missing_script_before_a_redirect_still_warns_once() {
    let others = [("scripts/a.js", JS)];
    assert_warns(
        "node --test scripts/nope.js > t.log 2> e.log",
        None,
        &others,
        &["scripts/nope.js"],
    );
}

#[test]
fn the_target_of_an_input_redirect_selects_the_job() {
    let others = [
        ("scripts/a.js", JS),
        ("scripts/x.sh", "echo\n"),
        ("scripts/x.py", "1\n"),
    ];
    for (run, changed) in [
        ("node < scripts/a.js", "scripts/a.js"),
        ("bash < scripts/x.sh", "scripts/x.sh"),
        ("sh <scripts/x.sh", "scripts/x.sh"),
        ("bash -s < scripts/x.sh", "scripts/x.sh"),
        ("python < scripts/x.py", "scripts/x.py"),
        ("cat < scripts/x.sh | bash", "scripts/x.sh"),
        ("v=$(< scripts/x.sh)", "scripts/x.sh"),
        (
            "while read l; do echo $l; done < scripts/x.sh",
            "scripts/x.sh",
        ),
        ("bash -c \"node < scripts/a.js\"", "scripts/a.js"),
    ] {
        assert_selects(run, &others, changed, true);
    }
}

#[test]
fn a_missing_target_of_an_input_redirect_warns_once() {
    let others = [("scripts/a.js", JS)];
    assert_warns(
        "bash < scripts/nope.sh",
        None,
        &others,
        &["scripts/nope.sh"],
    );
    assert_warns(
        "node < scripts/nope.js",
        None,
        &others,
        &["scripts/nope.js"],
    );
}

#[test]
fn a_command_in_a_process_substitution_after_a_redirect_links_its_script() {
    let others = [("scripts/gen.js", JS)];
    assert_selects(
        "echo x > >(node scripts/gen)",
        &others,
        "scripts/gen.js",
        true,
    );
    assert_warns(
        "echo x > >(node scripts/nope)",
        None,
        &others,
        &["scripts/nope"],
    );
}

#[test]
fn an_input_redirect_keeps_the_edge_of_main_for_the_script() {
    let others = [("scripts/a.js", JS), ("scripts/in.js", JS)];
    assert_selects(
        "node scripts/a.js < scripts/in.js",
        &others,
        "scripts/a.js",
        true,
    );
    assert_selects(
        "node scripts/a.js < scripts/in.js",
        &others,
        "scripts/in.js",
        true,
    );
}

#[test]
fn an_input_redirect_target_that_is_missing_warns_as_on_main() {
    let others = [("scripts/a.js", JS)];
    assert_warns(
        "node --test scripts/a.js < in.txt",
        None,
        &others,
        &["in.txt"],
    );
}

#[test]
fn the_here_string_and_the_read_write_redirect_keep_their_word_as_on_main() {
    let others = [("scripts/x.sh", "echo\n"), ("scripts/in.js", JS)];
    for run in [
        "bash <> scripts/x.sh",
        "bash <<< scripts/x.sh",
        "cat << scripts/x.sh\nbody\nscripts/x.sh",
    ] {
        assert_selects(run, &others, "scripts/x.sh", true);
    }
    for run in [
        "node scripts/a.js <> scripts/in.js",
        "node scripts/a.js <<< scripts/in.js",
    ] {
        assert_selects(run, &others, "scripts/in.js", true);
    }
    assert_warns(
        "bash <> scripts/nope.sh",
        None,
        &others,
        &["scripts/nope.sh"],
    );
    assert_warns(
        "bash <<< scripts/nope.sh",
        None,
        &others,
        &["scripts/nope.sh"],
    );
}

const OUTPUT_FORMS: [&str; 6] = [">", ">>", ">|", "&>", "&>>", "2>"];

#[test]
fn an_output_redirect_to_a_tracked_file_keeps_the_edge_of_main() {
    let others = [("scripts/a.js", JS), ("scripts/out.js", JS)];
    for form in OUTPUT_FORMS {
        let run = format!("node scripts/a.js {form} scripts/out.js");
        assert_no_warning(&run, None, &others);
        assert_selects(&run, &others, "scripts/out.js", true);
        assert_selects(&run, &others, "scripts/a.js", true);
        let run = format!("node scripts/a.js {form}scripts/out.js");
        assert_selects(&run, &others, "scripts/out.js", true);
    }
}

#[test]
fn an_output_redirect_to_a_missing_file_selects_the_job_without_a_warning() {
    let others = [("scripts/a.js", JS)];
    for form in OUTPUT_FORMS {
        let run = format!("node scripts/a.js {form} t.log");
        assert_no_warning(&run, None, &others);
        assert_selects(&run, &others, "scripts/a.js", true);
        let run = format!("node {form} t.log scripts/a.js");
        assert_no_warning(&run, None, &others);
        assert_selects(&run, &others, "scripts/a.js", true);
    }
}

#[test]
fn an_output_redirect_before_the_script_keeps_the_edge_of_the_target() {
    let others = [("scripts/a.js", JS), ("scripts/out.js", JS)];
    for form in OUTPUT_FORMS {
        let run = format!("node {form} scripts/out.js scripts/a.js");
        assert_no_warning(&run, None, &others);
        assert_selects(&run, &others, "scripts/out.js", true);
    }
}

#[test]
fn the_literal_output_target_is_linked_beside_a_file_with_an_extension() {
    let others = [
        ("scripts/a.js", JS),
        ("scripts/gen", "x\n"),
        ("scripts/gen.js", JS),
    ];
    assert_selects(
        "node scripts/a.js > scripts/gen",
        &others,
        "scripts/gen",
        true,
    );
}

#[test]
fn a_path_alias_for_the_target_does_not_change_the_edge_of_main() {
    let others = [
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"scripts/*\":[\"tools/*\"]}}}\n",
        ),
        ("scripts/a.js", JS),
        ("scripts/out.js", JS),
        ("tools/out.js", JS),
    ];
    for form in OUTPUT_FORMS {
        let run = format!("node scripts/a.js {form} scripts/out.js");
        assert_selects(&run, &others, "scripts/out.js", true);
        assert_selects(&run, &others, "tools/out.js", false);
    }
}

#[test]
fn a_missing_path_of_the_watch_option_warns() {
    let others = [("scripts/gen.js", JS)];
    assert_warns(
        "node --watch-path scripts/nope scripts/gen.js",
        None,
        &others,
        &["scripts/nope"],
    );
    assert_warns(
        "node --watch-path scripts/nope.js scripts/gen",
        None,
        &others,
        &["scripts/nope.js"],
    );
}

#[test]
fn a_tracked_path_of_the_watch_option_is_linked_without_a_warning() {
    let others = [("scripts/watched.js", JS), ("scripts/gen.js", JS)];
    let run = "node --watch-path scripts/watched.js scripts/gen.js";
    assert_no_warning(run, None, &others);
    assert_selects(run, &others, "scripts/watched.js", true);
}

#[test]
fn an_optional_env_file_has_no_warning_and_keeps_its_edge() {
    let others = [("scripts/gen.js", JS), ("scripts/local.env", "A=1\n")];
    assert_no_warning(
        "node --env-file-if-exists scripts/nope scripts/gen",
        None,
        &others[..1],
    );
    let run = "node --env-file-if-exists scripts/local.env scripts/gen";
    assert_no_warning(run, None, &others);
    assert_selects(run, &others, "scripts/local.env", true);
}
