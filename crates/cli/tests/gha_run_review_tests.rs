use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const TASKS: [&[&str]; 2] = [&["--task", "test"], &[]];

struct Job<'a> {
    name: &'a str,
    run: &'a str,
    directory: Option<&'a str>,
    default_directory: Option<&'a str>,
}

fn job<'a>(name: &'a str, run: &'a str) -> Job<'a> {
    Job {
        name,
        run,
        directory: None,
        default_directory: None,
    }
}

fn workflow(jobs: &[Job]) -> String {
    let mut text = String::from("on: push\njobs:\n");
    for job in jobs {
        text.push_str(&format!("  {}:\n    runs-on: ubuntu-latest\n", job.name));
        if let Some(directory) = job.default_directory {
            text.push_str(&format!(
                "    defaults:\n      run:\n        working-directory: {directory}\n"
            ));
        }
        text.push_str("    steps:\n      - run: |\n");
        for line in job.run.lines() {
            text.push_str(&format!("          {line}\n"));
        }
        if let Some(directory) = job.directory {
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
        .args(["--changed", changed])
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

fn selected(run: &Run) -> BTreeSet<String> {
    run.envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn workflow_selected(files: &[(&str, &str)], changed: &str) -> Vec<bool> {
    let repository = repository(files);
    TASKS
        .iter()
        .map(|task| {
            let mut extra = vec!["--no-cache"];
            extra.extend_from_slice(task);
            selected(&run_soll(repository.path(), changed, &extra)).contains(WORKFLOW)
        })
        .collect()
}

fn assert_selects(files: &[(&str, &str)], changed: &str, expected: bool) {
    assert_eq!(
        workflow_selected(files, changed),
        vec![expected; TASKS.len()],
        "changed {changed}, task test then default"
    );
}

const GHA_OFF_FORMS: [&str; 2] = [
    "[plugins]\ngha = false\n",
    "[resolve]\nworkspaces = true\nfile-relative = true\n[plugins.gha]\nenabled = false\n",
];

fn run_token_files(toml: Option<&str>) -> Vec<(String, String)> {
    let text = workflow(&[
        job(
            "tokens",
            "./scripts/t.sh\nbash .github/scripts/s.sh\ncat tools/act/action.yml",
        ),
        Job {
            name: "uses",
            run: "echo ok",
            directory: None,
            default_directory: None,
        },
    ]);
    let text = format!("{text}      - uses: ./.github/actions/l\n");
    let mut files = vec![
        (WORKFLOW.to_string(), text),
        ("scripts/t.sh".to_string(), "echo t\n".to_string()),
        (".github/scripts/s.sh".to_string(), "echo s\n".to_string()),
        (
            "tools/act/action.yml".to_string(),
            "name: a\nruns:\n  using: composite\n  steps: []\n".to_string(),
        ),
        (
            ".github/actions/l/action.yml".to_string(),
            "name: l\nruns:\n  using: composite\n  steps: []\n".to_string(),
        ),
    ];
    if let Some(toml) = toml {
        files.push(("soll.toml".to_string(), toml.to_string()));
    }
    files
}

fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
    files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect()
}

#[test]
fn a_disabled_gha_plugin_gives_no_run_token_edge() {
    let on = run_token_files(None);
    for changed in [
        "scripts/t.sh",
        ".github/scripts/s.sh",
        "tools/act/action.yml",
    ] {
        assert_selects(&borrowed(&on), changed, true);
    }
    for form in GHA_OFF_FORMS {
        let off = run_token_files(Some(form));
        for changed in [
            "scripts/t.sh",
            ".github/scripts/s.sh",
            "tools/act/action.yml",
        ] {
            assert_selects(&borrowed(&off), changed, false);
        }
    }
}

fn cold(repository: &Path, changed: &str) -> BTreeSet<String> {
    selected(&run_soll(repository, changed, &["--no-cache"]))
}

fn warm(repository: &Path, changed: &str) -> BTreeSet<String> {
    selected(&run_soll(repository, changed, &[]))
}

#[test]
fn a_warm_run_after_a_toggle_of_the_gha_plugin_equals_a_cold_run() {
    let changed = [
        "scripts/t.sh",
        ".github/scripts/s.sh",
        "tools/act/action.yml",
    ];
    for form in GHA_OFF_FORMS {
        let files = run_token_files(None);
        let repository = repository(&borrowed(&files));
        let root = repository.path();
        for path in changed {
            let found = warm(root, path);
            assert_eq!(found, cold(root, path), "on, {path}");
            assert!(found.contains(WORKFLOW), "on, {path}");
        }
        std::fs::write(root.join("soll.toml"), form).expect("a config");
        for path in changed {
            let found = warm(root, path);
            assert_eq!(found, cold(root, path), "toggled off, {form}, {path}");
            assert!(!found.contains(WORKFLOW), "toggled off, {form}, {path}");
        }
        std::fs::remove_file(root.join("soll.toml")).expect("a removed config");
        for path in changed {
            let found = warm(root, path);
            assert_eq!(found, cold(root, path), "toggled on, {path}");
            assert!(found.contains(WORKFLOW), "toggled on, {path}");
        }
    }
}

#[test]
fn a_working_directory_with_an_expression_keeps_the_tokens() {
    let text = workflow(&[
        Job {
            directory: Some("${{ github.workspace }}/pkg"),
            ..job("sub", "node scripts/sub.js")
        },
        Job {
            directory: Some("${{ github.workspace }}"),
            ..job("root", "node scripts/root.js")
        },
        Job {
            directory: Some("$GITHUB_WORKSPACE"),
            ..job("variable", "node scripts/variable.js")
        },
        Job {
            directory: Some("${{ matrix.dir }}"),
            ..job(
                "matrix",
                "node scripts/matrix.js\nnode $GITHUB_WORKSPACE/scripts/absolute.js\nnode nothing/here.js",
            )
        },
        Job {
            default_directory: Some("${{ env.DIR }}"),
            ..job("default", "node scripts/default.js")
        },
    ]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("pkg/scripts/sub.js", "export {};\n"),
        ("scripts/sub.js", "export {};\n"),
        ("scripts/root.js", "export {};\n"),
        ("scripts/variable.js", "export {};\n"),
        ("scripts/matrix.js", "export {};\n"),
        ("scripts/absolute.js", "export {};\n"),
        ("scripts/default.js", "export {};\n"),
    ];
    assert_selects(&files, "pkg/scripts/sub.js", true);
    assert_selects(&files, "scripts/sub.js", false);
    for changed in [
        "scripts/root.js",
        "scripts/variable.js",
        "scripts/matrix.js",
        "scripts/absolute.js",
        "scripts/default.js",
    ] {
        assert_selects(&files, changed, true);
    }
}

#[test]
fn a_workspace_expression_without_spaces_is_the_repository_root() {
    let text = workflow(&[Job {
        directory: Some("pkg"),
        ..job("compact", "cd ${{github.workspace}}\nnode scripts/gen.js")
    }]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/gen.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ];
    assert_selects(&files, "scripts/gen.js", true);
    assert_selects(&files, "pkg/scripts/gen.js", false);
}

fn heredoc_files(run: &str) -> (String, [(&'static str, &'static str); 2]) {
    (
        workflow(&[job("doc", run)]),
        [
            ("scripts/gen.js", "export {};\n"),
            ("pkg/scripts/gen.js", "export {};\n"),
        ],
    )
}

fn assert_base(run: &str, root: bool) {
    let (text, rest) = heredoc_files(run);
    let files = [(WORKFLOW, text.as_str()), rest[0], rest[1]];
    assert_selects(&files, "scripts/gen.js", root);
    assert_selects(&files, "pkg/scripts/gen.js", !root);
}

#[test]
fn an_apostrophe_in_a_heredoc_does_not_change_the_quote_state() {
    assert_base(
        "cat <<'EOF' > a.txt\nit's here\nEOF\ncd pkg\ncat <<EOF > b.txt\ndon't\nEOF\nnode scripts/gen.js",
        false,
    );
}

#[test]
fn a_cd_line_in_a_heredoc_does_not_move_the_base() {
    for opener in ["<<EOF", "<<'EOF'", "<<\"EOF\"", "<<-EOF"] {
        assert_base(
            &format!("cat {opener}\ncd pkg\nEOF\nnode scripts/gen.js"),
            true,
        );
    }
}

#[test]
fn an_unterminated_heredoc_keeps_the_tokens_after_it() {
    assert_base("cat <<EOF\ncd pkg\nnode scripts/gen.js", false);
}

#[test]
fn a_here_string_is_not_a_heredoc() {
    assert_base("cat <<< word\ncd pkg\nnode scripts/gen.js", false);
}

fn warnings(run: &Run) -> Vec<(String, String)> {
    run.envelope["warnings"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|warning| {
                    (
                        warning["file"].as_str().unwrap_or_default().to_string(),
                        warning["message"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_named_script_that_does_not_exist_gives_one_warning() {
    let text = workflow(&[job(
        "named",
        "./scripts/missing.sh\nbash scripts/nope.sh\nnode scripts/gone.js\npython scripts/gone.py\nsh scripts/x.sh\n./scripts/real.sh\n./scripts/*.sh\nbash $DIR/x.sh\npython -m pkg.mod\n./dist/out.js\nnode dist/cli.js\nbash scripts/missing.sh",
    )]);
    let files = [
        (WORKFLOW, text.as_str()),
        ("scripts/real.sh", "echo r\n"),
        ("pkg/mod.py", "x = 1\n"),
    ];
    let repository = repository(&files);
    for task in TASKS {
        let mut extra = vec!["--no-cache", "--strict"];
        extra.extend_from_slice(task);
        let run = run_soll(repository.path(), "scripts/real.sh", &extra);
        assert_eq!(run.code, Some(0), "task {task:?}");
        assert_eq!(
            run.envelope["errors"],
            serde_json::json!([]),
            "task {task:?}"
        );
        let found = warnings(&run);
        let expected = [
            "scripts/missing.sh",
            "scripts/nope.sh",
            "scripts/gone.js",
            "scripts/gone.py",
            "scripts/x.sh",
        ];
        assert_eq!(found.len(), expected.len(), "task {task:?}: {found:?}");
        for token in expected {
            let hits: Vec<_> = found
                .iter()
                .filter(|(file, message)| file == WORKFLOW && message.contains(token))
                .collect();
            assert_eq!(hits.len(), 1, "task {task:?}, token {token}: {found:?}");
        }
    }
}
