use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

type Files = Vec<(String, String)>;

const NPM_NAME: &str = "leftpad";

fn file(path: &str, content: &str) -> (String, String) {
    (path.to_string(), content.to_string())
}

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn workspace(members: &[&str], root_package: Option<String>) -> String {
    let list: Vec<String> = members
        .iter()
        .map(|member| format!("\"{member}\""))
        .collect();
    format!(
        "{}[workspace]\nmembers = [{}]\n",
        root_package.unwrap_or_default(),
        list.join(", ")
    )
}

fn library(dir: &str, name: &str) -> Files {
    vec![
        file(&format!("{dir}/Cargo.toml"), &package(name, "")),
        file(&format!("{dir}/src/lib.rs"), "pub mod dep;\n"),
        file(&format!("{dir}/src/dep.rs"), "pub fn v() {}\n"),
    ]
}

fn cargo_root_package(name: &str) -> Files {
    let mut files = vec![
        file(
            "Cargo.toml",
            &workspace(&["crates/a"], Some(package(name, ""))),
        ),
        file("src/lib.rs", ""),
    ];
    files.extend(library("crates/a", "a"));
    files
}

fn cargo_path_dependency_outside_members() -> Files {
    let mut files = vec![
        file("Cargo.toml", &workspace(&["crates/a"], None)),
        file(
            "crates/a/Cargo.toml",
            &package(
                "a",
                &format!("[dependencies]\n{NPM_NAME} = {{ path = \"../../vend/n\" }}\n"),
            ),
        ),
        file("crates/a/src/lib.rs", ""),
    ];
    files.extend(library("vend/n", NPM_NAME));
    files
}

fn cargo_double_star_member() -> Files {
    let mut files = vec![file("Cargo.toml", &workspace(&["crates/**"], None))];
    files.extend(library("crates/g/h", NPM_NAME));
    files
}

fn test_source(specifier: &str) -> String {
    format!("import p from '{specifier}';\nimport {{ test }} from 'vitest';\ntest('x', () => p);\n")
}

fn npm_lock(version: &str) -> String {
    format!(
        "{{\n  \"name\": \"js\",\n  \"version\": \"1.0.0\",\n  \"lockfileVersion\": 3,\n  \"requires\": true,\n  \"packages\": {{\n    \"\": {{\"name\": \"js\", \"version\": \"1.0.0\", \"dependencies\": {{\"{NPM_NAME}\": \"^1\"}}}},\n    \"node_modules/{NPM_NAME}\": {{\"version\": \"{version}\", \"resolved\": \"https://registry.npmjs.org/{NPM_NAME}/-/{NPM_NAME}-{version}.tgz\", \"integrity\": \"sha512-{version}\"}}\n  }}\n}}\n"
    )
}

fn pnpm_lock(version: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    dependencies:\n      {NPM_NAME}:\n        specifier: ^1\n        version: {version}\n\npackages:\n\n  {NPM_NAME}@{version}:\n    resolution: {{integrity: sha512-{version}}}\n\nsnapshots:\n\n  {NPM_NAME}@{version}: {{}}\n"
    )
}

fn bun_lock(version: &str) -> String {
    format!(
        "{{\n  \"lockfileVersion\": 1,\n  \"workspaces\": {{\"\": {{\"name\": \"js\", \"dependencies\": {{\"{NPM_NAME}\": \"^1\"}}}}}},\n  \"packages\": {{\"{NPM_NAME}\": [\"{NPM_NAME}@{version}\", \"\", {{}}, \"sha512-{version}\"]}}\n}}\n"
    )
}

fn root_package_json() -> String {
    format!(
        "{{\"name\": \"js\", \"version\": \"1.0.0\", \"private\": true, \"dependencies\": {{\"{NPM_NAME}\": \"^1\"}}, \"devDependencies\": {{\"vitest\": \"^3\"}}}}\n"
    )
}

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

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn selected_after_bump(files: Files, lockfile: &str, lock: fn(&str) -> String) -> BTreeSet<String> {
    let repo = TempDir::new().expect("create temp dir");
    let root = repo.path();
    for (path, content) in &files {
        write(root, path, content);
    }
    write(root, lockfile, &lock("1.0.0"));
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    write(root, lockfile, &lock("1.0.1"));
    git(root, &["commit", "-am", "bump"]);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--task",
            "test",
            "--base",
            "HEAD~1",
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_string())
        .collect()
}

fn single_package_files(cargo: Files) -> Files {
    let mut files = cargo;
    files.extend([
        file("package.json", &root_package_json()),
        file("web/x.test.js", &test_source(NPM_NAME)),
        file("web/sub.test.js", &test_source(&format!("{NPM_NAME}/sub"))),
    ]);
    files
}

fn assert_bump_selects(files: Files, lockfile: &str, lock: fn(&str) -> String, tests: &[&str]) {
    let selected = selected_after_bump(files, lockfile, lock);
    for test in tests {
        assert!(
            selected.contains(*test),
            "a bump of {NPM_NAME} in {lockfile} must select {test}, selected: {selected:?}"
        );
    }
}

const WEB_TESTS: &[&str] = &["web/x.test.js", "web/sub.test.js"];

#[test]
fn js_control_without_a_cargo_package_of_the_same_name() {
    let files = single_package_files(cargo_root_package("root_only"));
    assert_bump_selects(files, "package-lock.json", npm_lock, WEB_TESTS);
}

#[test]
fn js_root_package_with_the_name_of_an_npm_dependency() {
    let files = single_package_files(cargo_root_package(NPM_NAME));
    assert_bump_selects(files, "package-lock.json", npm_lock, WEB_TESTS);
}

#[test]
fn js_path_dependency_outside_the_members_with_the_name_of_an_npm_dependency() {
    let files = single_package_files(cargo_path_dependency_outside_members());
    assert_bump_selects(files, "package-lock.json", npm_lock, WEB_TESTS);
}

#[test]
fn js_double_star_member_with_the_name_of_an_npm_dependency() {
    let files = single_package_files(cargo_double_star_member());
    assert_bump_selects(files, "package-lock.json", npm_lock, WEB_TESTS);
}

fn npm_workspace_files(cargo: Files) -> Files {
    let mut files = cargo;
    files.extend([
        file(
            "package.json",
            "{\"name\": \"mono\", \"private\": true, \"workspaces\": [\"packages/*\"]}\n",
        ),
        file(
            "packages/web/package.json",
            &format!(
                "{{\"name\": \"web\", \"version\": \"1.0.0\", \"dependencies\": {{\"{NPM_NAME}\": \"^1\"}}}}\n"
            ),
        ),
        file("packages/web/x.test.js", &test_source(NPM_NAME)),
    ]);
    files
}

#[test]
fn jsws_control_without_a_cargo_package_of_the_same_name() {
    let files = npm_workspace_files(cargo_root_package("root_only"));
    assert_bump_selects(
        files,
        "package-lock.json",
        npm_lock,
        &["packages/web/x.test.js"],
    );
}

#[test]
fn jsws_root_package_with_the_name_of_an_npm_dependency() {
    let files = npm_workspace_files(cargo_root_package(NPM_NAME));
    assert_bump_selects(
        files,
        "package-lock.json",
        npm_lock,
        &["packages/web/x.test.js"],
    );
}

fn lockfile_files(cargo: Files) -> Files {
    let mut files = cargo;
    files.extend([
        file(
            "package.json",
            &format!(
                "{{\"name\": \"js\", \"version\": \"1.0.0\", \"private\": true, \"dependencies\": {{\"{NPM_NAME}\": \"^1\"}}}}\n"
            ),
        ),
        file("web/x.test.js", &test_source(NPM_NAME)),
    ]);
    files
}

#[test]
fn jslock_pnpm_control_without_a_cargo_package_of_the_same_name() {
    let files = lockfile_files(cargo_root_package("root_only"));
    assert_bump_selects(files, "pnpm-lock.yaml", pnpm_lock, &["web/x.test.js"]);
}

#[test]
fn jslock_pnpm_root_package_with_the_name_of_an_npm_dependency() {
    let files = lockfile_files(cargo_root_package(NPM_NAME));
    assert_bump_selects(files, "pnpm-lock.yaml", pnpm_lock, &["web/x.test.js"]);
}

#[test]
fn jslock_bun_control_without_a_cargo_package_of_the_same_name() {
    let files = lockfile_files(cargo_root_package("root_only"));
    assert_bump_selects(files, "bun.lock", bun_lock, &["web/x.test.js"]);
}

#[test]
fn jslock_bun_root_package_with_the_name_of_an_npm_dependency() {
    let files = lockfile_files(cargo_root_package(NPM_NAME));
    assert_bump_selects(files, "bun.lock", bun_lock, &["web/x.test.js"]);
}
