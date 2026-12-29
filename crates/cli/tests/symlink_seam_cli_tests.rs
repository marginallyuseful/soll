#![cfg(unix)]

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = false\n";
const TSCONFIG: &str = "{\"compilerOptions\":{\"module\":\"esnext\",\"moduleResolution\":\"bundler\"},\"include\":[\"src\",\"test\"]}\n";
const SPEC_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";
const TASKS: [&str; 2] = ["default", "test"];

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

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn repository(files: &[(&str, &str)], link: Option<(&str, &str)>) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(root, "soll.toml", SOLL_TOML);
    for (path, content) in files {
        write(root, path, content);
    }
    if let Some((target, path)) = link {
        symlink(target, root.join(path)).expect("a symlink");
    }
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "first"]);
    repository
}

fn envelope(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selection(root: &Path, selector: &[&str], task: &str) -> BTreeSet<String> {
    let mut args = vec!["affected", "--no-cache"];
    args.extend(selector);
    if task != "default" {
        args.extend(["--task", task]);
    }
    let value = envelope(root, &args);
    value["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {value}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn vitest_files(folder: &str) -> Vec<(&'static str, String)> {
    vec![
        ("app/package.json", "{\"name\":\"app\",\"version\":\"1.0.0\"}\n".to_string()),
        (
            "app/vitest.config.mjs",
            format!("import {{ mergeConfig }} from \"vitest/config\";\nimport extra from \"./{folder}/extra.mjs\";\nexport default mergeConfig({{ test: {{ name: \"app\" }} }}, extra);\n"),
        ),
        (
            "app/real/extra.mjs",
            "export default { test: { include: [\"**/*.check.mjs\"] } };\n".to_string(),
        ),
        ("app/src/a.test.mjs", SPEC_FILE.to_string()),
        ("app/src/b.check.mjs", SPEC_FILE.to_string()),
    ]
}

fn vitest_repository(through_link: bool) -> TempDir {
    let folder = if through_link { "linkdir" } else { "real" };
    let files = vitest_files(folder);
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    let link = through_link.then_some(("real", "app/linkdir"));
    repository(&files, link)
}

#[test]
fn a_vitest_layer_through_a_symlinked_folder_gives_the_include_of_the_layer() {
    let mut problems = Vec::new();
    for task in TASKS {
        let control = vitest_repository(false);
        let expected = selection(control.path(), &["--changed", "app/real/extra.mjs"], task);
        assert!(expected.contains("app/src/b.check.mjs"), "{expected:?}");
        let linked = vitest_repository(true);
        let found = selection(linked.path(), &["--changed", "app/real/extra.mjs"], task);
        if found != expected {
            problems.push(format!(
                "task {task}: link {found:?}, real path {expected:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_edge_through_the_link_has_the_specifier_and_the_unresolved_edge_of_main_stays() {
    let repository = vitest_repository(true);
    let value = envelope(repository.path(), &["inspect", "app/vitest.config.mjs"]);
    let edges: Vec<(String, String, String)> = value["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| edge["from"] == "app/vitest.config.mjs")
        .map(|edge| {
            (
                edge["kind"].as_str().unwrap_or_default().to_string(),
                edge["to"].as_str().unwrap_or_default().to_string(),
                edge["rawSpecifier"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )
        })
        .collect();
    let raw = "./linkdir/extra.mjs".to_string();
    assert!(
        edges.contains(&("Unresolved".to_string(), raw.clone(), raw.clone())),
        "the edge of main is gone: {edges:?}"
    );
    assert!(
        edges.contains(&(
            "Resolved".to_string(),
            "app/real/extra.mjs".to_string(),
            raw
        )),
        "the edge through the link is missing: {edges:?}"
    );
}

fn deleted_repository(through_link: bool) -> TempDir {
    let folder = if through_link { "linkdir" } else { "real" };
    let importer = format!(
        "import {{ a }} from '../src/{folder}/a';\ntest('k', () => {{ expect(a).toBe(1); }});\n"
    );
    let repository = repository(
        &[
            ("tsconfig.json", TSCONFIG),
            ("src/real/a.ts", "export const a = 1;\n"),
            ("src/real/b.ts", "export const b = 1;\n"),
            ("test/k.test.ts", &importer),
        ],
        through_link.then_some(("real", "src/linkdir")),
    );
    let root = repository.path();
    git(root, &["rm", "--quiet", "src/real/a.ts"]);
    git(root, &["commit", "--quiet", "-m", "delete"]);
    repository
}

#[test]
fn a_deleted_file_behind_a_symlinked_folder_selects_the_test_like_the_real_path() {
    let mut problems = Vec::new();
    for task in TASKS {
        let control = deleted_repository(false);
        let expected = selection(control.path(), &["--base", "HEAD~1"], task);
        assert!(expected.contains("test/k.test.ts"), "{expected:?}");
        let linked = deleted_repository(true);
        let found = selection(linked.path(), &["--base", "HEAD~1"], task);
        if found != expected {
            problems.push(format!(
                "task {task}: link {found:?}, real path {expected:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
