use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const TASKS: [&[&str]; 2] = [&["--task", "test"], &[]];

fn workflow(jobs: &[(&str, &str, Option<&str>)]) -> String {
    let mut text = String::from("on: push\njobs:\n");
    for (name, run, directory) in jobs {
        text.push_str(&format!(
            "  {name}:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n"
        ));
        for line in run.lines() {
            text.push_str(&format!("          {line}\n"));
        }
        if let Some(directory) = directory {
            text.push_str(&format!("        working-directory: {directory}\n"));
        }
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

struct Run {
    envelope: Value,
    code: Option<i32>,
}

fn run_soll(repository: &Path, changed: &str, extra: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(["--changed", changed, "--no-cache"])
        .args(extra)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true);
    Run {
        envelope,
        code: output.status.code(),
    }
}

fn jobs(run: &Run) -> Vec<String> {
    run.envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW)
        .and_then(|file| file["annotations"]["gha.affected_jobs"].as_array())
        .map(|jobs| {
            jobs.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn workflow_selected(run: &Run) -> bool {
    run.envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .any(|file| file["path"] == WORKFLOW)
}

fn selected_jobs(files: &[(&str, &str)], changed: &str) -> Vec<Vec<String>> {
    let repository = repository(files);
    TASKS
        .iter()
        .map(|task| {
            let run = run_soll(repository.path(), changed, task);
            let mut found = jobs(&run);
            if found.is_empty() && workflow_selected(&run) {
                found.push("(workflow without a job)".to_string());
            }
            found
        })
        .collect()
}

fn assert_jobs(files: &[(&str, &str)], changed: &str, expected: &[&str]) {
    for (task, found) in TASKS.iter().zip(selected_jobs(files, changed)) {
        assert_eq!(found, expected, "task {task:?}, changed {changed}");
    }
}

#[test]
fn the_word_cd_in_a_string_or_an_argument_does_not_move_the_base() {
    let text = workflow(&[
        ("quoted", "echo \"cd failed\"\nnode scripts/gen.js", None),
        (
            "message",
            "git commit -m \"chore: cd pipeline\"\nnode scripts/gen.js",
            None,
        ),
        (
            "annotation",
            "echo ::error::cannot cd here\nnode scripts/gen.js",
            None,
        ),
        (
            "remote",
            "ssh host \"cd /srv/app && ls\"\nnode scripts/gen.js",
            None,
        ),
        ("moved", "cd pkg\nnode scripts/gen.js", None),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(
        &files,
        "scripts/gen.js",
        &["annotation", "message", "quoted", "remote"],
    );
    assert_jobs(&files, "pkg/scripts/gen.js", &["moved"]);
}

#[test]
fn a_cd_inside_quotes_moves_only_the_quoted_command() {
    let text = workflow(&[(
        "nested",
        "bash -c 'cd pkg && node scripts/gen.js'\nnode scripts/root.js",
        None,
    )]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/root.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(&files, "pkg/scripts/gen.js", &["nested"]);
    assert_jobs(&files, "scripts/root.js", &["nested"]);
}

#[test]
fn a_hash_inside_quotes_does_not_start_a_comment() {
    let text = workflow(&[
        ("quoted", "echo \"Step # 1\" && node scripts/gen.js", None),
        ("comment", "echo done # node scripts/gen.js", None),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(&files, "scripts/gen.js", &["quoted"]);
}

#[test]
fn a_cd_to_the_workspace_means_the_repository_root() {
    let text = workflow(&[
        (
            "variable",
            "cd \"$GITHUB_WORKSPACE\"\nnode scripts/gen.js",
            Some("pkg"),
        ),
        (
            "expression",
            "cd ${{ github.workspace }}\nnode scripts/gen.js",
            Some("pkg"),
        ),
        (
            "toplevel",
            "cd \"$(git rev-parse --show-toplevel)\"\nnode scripts/gen.js",
            Some("pkg"),
        ),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(
        &files,
        "scripts/gen.js",
        &["expression", "toplevel", "variable"],
    );
    assert_jobs(&files, "pkg/scripts/gen.js", &[]);
}

#[test]
fn a_cd_to_an_unknown_folder_keeps_the_later_tokens_for_the_last_base_and_the_root() {
    let text = workflow(&[
        ("unknown", "cd \"$DIR\"\nnode scripts/gen.js", Some("pkg")),
        ("home", "cd ~\nnode scripts/only.js", None),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
        ("scripts/only.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(&files, "scripts/gen.js", &["unknown"]);
    assert_jobs(&files, "pkg/scripts/gen.js", &["unknown"]);
    assert_jobs(&files, "scripts/only.js", &["home"]);
}

#[test]
fn a_pushd_moves_the_base_until_the_popd() {
    let text = workflow(&[
        (
            "stack",
            "pushd pkg\nnode scripts/gen.js\npopd\nnode scripts/root.js",
            None,
        ),
        ("dynamic", "pushd \"$DIR\"\nnode scripts/dynamic.js", None),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/root.js", "export {};\n"),
        ("scripts/dynamic.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(&files, "pkg/scripts/gen.js", &["stack"]);
    assert_jobs(&files, "scripts/root.js", &["stack"]);
    assert_jobs(&files, "scripts/dynamic.js", &["dynamic"]);
}

#[test]
fn a_cd_with_the_folder_on_the_next_line_moves_the_base() {
    let text = workflow(&[("joined", "cd \\\n  pkg\nnode scripts/gen.js", None)]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_jobs(&files, "pkg/scripts/gen.js", &["joined"]);
    assert_jobs(&files, "scripts/gen.js", &[]);
}

const ALIAS_CONFIG: &str = "export default { resolve: { alias: { vue: './packages/vue/src/index.ts', test: './lib/test.ts', build: './lib/build.ts' } } }\n";

#[test]
fn a_word_of_a_shell_line_does_not_go_through_a_javascript_alias() {
    let text = workflow(&[("words", "npm i vue\nnpm test\nnpm run build", None)]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("vite.config.ts", ALIAS_CONFIG),
        ("packages/vue/src/index.ts", "export const x = 1;\n"),
        ("lib/test.ts", "export const x = 1;\n"),
        ("lib/build.ts", "export const x = 1;\n"),
        (
            "src/app.test.ts",
            "import { x } from 'vue';\nexport { x };\n",
        ),
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
    ];
    for changed in ["packages/vue/src/index.ts", "lib/test.ts", "lib/build.ts"] {
        assert_jobs(&files, changed, &[]);
    }
}

#[test]
fn an_import_of_a_source_file_through_the_alias_stays() {
    let text = workflow(&[("words", "npm i vue", None)]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("vite.config.ts", ALIAS_CONFIG),
        ("packages/vue/src/index.ts", "export const x = 1;\n"),
        (
            "src/app.test.ts",
            "import { x } from 'vue';\nexport { x };\n",
        ),
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
    ];
    let repository = repository(&files);
    for task in TASKS {
        let run = run_soll(repository.path(), "packages/vue/src/index.ts", task);
        let paths: Vec<&str> = run.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|file| file["path"].as_str())
            .collect();
        assert!(
            paths.contains(&"src/app.test.ts"),
            "task {task:?}: {paths:?}"
        );
    }
}

#[test]
fn a_path_to_write_in_an_existing_folder_gives_no_error_and_no_strict_failure() {
    let text = workflow(&[(
        "outputs",
        "esbuild x --outfile dist/out.js\nmkdir -p scripts/out\n./scripts/a.sh > dist/log.txt",
        None,
    )]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("dist/.keep", ""),
        ("scripts/a.sh", "exit 0\n"),
    ];
    let repository = repository(&files);
    for task in TASKS {
        let mut extra = task.to_vec();
        extra.push("--strict");
        let run = run_soll(repository.path(), "scripts/a.sh", &extra);
        assert_eq!(jobs(&run), vec!["outputs"], "task {task:?}");
        assert_eq!(
            run.envelope["errors"],
            serde_json::json!([]),
            "task {task:?}"
        );
        assert_eq!(run.code, Some(0), "task {task:?}");
    }
}

#[test]
fn a_dot_token_with_a_working_directory_names_no_file_below_it() {
    let text = workflow(&[
        ("current", "docker build .", Some("pkg")),
        ("parent", "ls ..", Some("a/b")),
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("pkg/pkg", "x\n"),
        ("a/b/a", "x\n"),
        ("a/b/c.js", "export {};\n"),
    ];
    assert_jobs(&files, "pkg/pkg", &[]);
    assert_jobs(&files, "a/b/a", &[]);
}
