use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const UTIL: &str = "export const v = 1;\n";
const ALIAS_IMPORT: &str = "import { v } from \"@lib/util\";\nv;\n";
const APP_TEST: &str = "packages/app/src/a.test.ts";
const WEB_TEST: &str = "packages/web/src/b.test.ts";
const PLAIN_TEST: &str = "packages/plain/src/p.test.ts";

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

fn build_repo(files: &[(&str, &str)], link_tsconfig_package: bool) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let mut all: Vec<(&str, &str)> = vec![(
        "package.json",
        r#"{"name":"demo","private":true,"workspaces":["packages/*"]}"#,
    )];
    all.extend_from_slice(files);
    for (path, content) in all {
        let target = root.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).unwrap();
    }
    if link_tsconfig_package {
        std::fs::write(root.join(".gitignore"), "node_modules\n").unwrap();
        std::fs::create_dir_all(root.join("node_modules/@scope")).unwrap();
        std::os::unix::fs::symlink(
            "../../packages/tsconfig",
            root.join("node_modules/@scope/tsconfig"),
        )
        .unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn affected(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--changed",
            changed,
            "--task",
            "test",
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    value["data"]["files"]
        .as_array()
        .expect("files array")
        .iter()
        .map(|f| f["path"].as_str().expect("path").to_string())
        .collect()
}

fn assert_selects(repo: &TempDir, changed: &str, test: &str) {
    let files = affected(repo.path(), changed);
    assert!(
        files.contains(test),
        "{changed} must select {test}; selected: {files:?}"
    );
}

fn assert_skips(repo: &TempDir, changed: &str, test: &str) {
    let files = affected(repo.path(), changed);
    assert!(
        !files.contains(test),
        "{changed} must not select {test}; selected: {files:?}"
    );
}

fn app_package() -> [(&'static str, &'static str); 2] {
    [
        ("packages/app/package.json", r#"{"name":"@demo/app"}"#),
        (APP_TEST, ALIAS_IMPORT),
    ]
}

fn relative_extends() -> TempDir {
    let mut files = vec![
        (
            "tsconfig.base.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["./libs/*"]}}}"#,
        ),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":"../../tsconfig.base.json"}"#,
        ),
        ("libs/util.ts", UTIL),
        ("libs/other.ts", UTIL),
        ("packages/plain/package.json", r#"{"name":"@demo/plain"}"#),
        ("packages/plain/tsconfig.json", r#"{"compilerOptions":{}}"#),
        (PLAIN_TEST, ALIAS_IMPORT),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

fn package_extends(extends: &str, linked: bool) -> TempDir {
    let tsconfig = format!(r#"{{"extends":"{extends}"}}"#);
    let mut files = vec![
        (
            "packages/tsconfig/package.json",
            r#"{"name":"@scope/tsconfig"}"#,
        ),
        (
            "packages/tsconfig/base.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["../../libs/*"]}}}"#,
        ),
        ("packages/app/tsconfig.json", tsconfig.as_str()),
        ("libs/util.ts", UTIL),
        ("libs/other.ts", UTIL),
        ("packages/plain/package.json", r#"{"name":"@demo/plain"}"#),
        ("packages/plain/tsconfig.json", r#"{"compilerOptions":{}}"#),
        (PLAIN_TEST, ALIAS_IMPORT),
    ];
    files.extend(app_package());
    build_repo(&files, linked)
}

fn package_with_exports() -> TempDir {
    let mut files = vec![
        (
            "packages/tsconfig/package.json",
            r#"{"name":"@scope/tsconfig","exports":{".":"./configs/main.json","./base.json":"./configs/base.json"}}"#,
        ),
        (
            "packages/tsconfig/configs/base.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["../../../libs/*"]}}}"#,
        ),
        (
            "packages/tsconfig/configs/main.json",
            r#"{"compilerOptions":{"strict":true}}"#,
        ),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":"@scope/tsconfig/base.json"}"#,
        ),
        ("libs/util.ts", UTIL),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

fn array_extends() -> TempDir {
    let mut files = vec![
        ("strict.json", r#"{"compilerOptions":{"strict":true}}"#),
        (
            "aliases.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["./libs/*"]}}}"#,
        ),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":["../../strict.json","../../aliases.json"]}"#,
        ),
        ("libs/util.ts", UTIL),
        ("libs/other.ts", UTIL),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

fn base_url_in_extended() -> TempDir {
    let mut files = vec![
        (
            "config/base.json",
            r#"{"compilerOptions":{"baseUrl":"../src-root","paths":{"@lib/*":["libs/*"]}}}"#,
        ),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":"../../config/base.json"}"#,
        ),
        ("src-root/libs/util.ts", UTIL),
        ("src-root/libs/other.ts", UTIL),
        ("libs/util.ts", UTIL),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

fn base_url_only_in_extended() -> TempDir {
    build_repo(
        &[
            (
                "config/base.json",
                r#"{"compilerOptions":{"baseUrl":"../src-root"}}"#,
            ),
            (
                "packages/app/tsconfig.json",
                r#"{"extends":"../../config/base.json"}"#,
            ),
            ("packages/app/package.json", r#"{"name":"@demo/app"}"#),
            (APP_TEST, "import { v } from \"libs/util\";\nv;\n"),
            ("src-root/libs/util.ts", UTIL),
            ("src-root/libs/other.ts", UTIL),
        ],
        false,
    )
}

fn config_dir_extended(base: &str) -> TempDir {
    build_repo(
        &[
            ("config/base.json", base),
            (
                "packages/app/tsconfig.json",
                r#"{"extends":"../../config/base.json"}"#,
            ),
            (
                "packages/web/tsconfig.json",
                r#"{"extends":"../../config/base.json"}"#,
            ),
            ("packages/app/package.json", r#"{"name":"@demo/app"}"#),
            ("packages/web/package.json", r#"{"name":"@demo/web"}"#),
            ("packages/app/lib/util.ts", UTIL),
            ("packages/app/lib/other.ts", UTIL),
            ("packages/web/lib/util.ts", UTIL),
            ("packages/app/src/lib/util.ts", UTIL),
            ("packages/app/src/lib/other.ts", UTIL),
            ("packages/web/src/lib/util.ts", UTIL),
            ("config/lib/util.ts", UTIL),
            (APP_TEST, ALIAS_IMPORT),
            (WEB_TEST, ALIAS_IMPORT),
        ],
        false,
    )
}

fn config_dir_in_paths() -> TempDir {
    config_dir_extended(r#"{"compilerOptions":{"paths":{"@lib/*":["${configDir}/lib/*"]}}}"#)
}

fn config_dir_in_base_url() -> TempDir {
    config_dir_extended(
        r#"{"compilerOptions":{"baseUrl":"${configDir}/src","paths":{"@lib/*":["lib/*"]}}}"#,
    )
}

fn chain_of_two() -> TempDir {
    let mut files = vec![
        (
            "tsconfig.base.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["./libs/*"]}}}"#,
        ),
        ("config/mid.json", r#"{"extends":"../tsconfig.base.json"}"#),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":"../../config/mid.json"}"#,
        ),
        ("libs/util.ts", UTIL),
        ("libs/other.ts", UTIL),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

fn package_chain() -> TempDir {
    let mut files = vec![
        (
            "packages/tsconfig/package.json",
            r#"{"name":"@scope/tsconfig"}"#,
        ),
        (
            "packages/tsconfig/base.json",
            r#"{"extends":"./core.json"}"#,
        ),
        (
            "packages/tsconfig/core.json",
            r#"{"compilerOptions":{"paths":{"@lib/*":["../../libs/*"]}}}"#,
        ),
        (
            "packages/app/tsconfig.json",
            r#"{"extends":"@scope/tsconfig/base.json"}"#,
        ),
        ("libs/util.ts", UTIL),
    ];
    files.extend(app_package());
    build_repo(&files, false)
}

#[test]
fn relative_extends_alias_target_selects_the_test() {
    assert_selects(&relative_extends(), "libs/util.ts", APP_TEST);
}

#[test]
fn relative_extends_base_config_selects_the_test() {
    assert_selects(&relative_extends(), "tsconfig.base.json", APP_TEST);
}

#[test]
fn package_name_extends_alias_target_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base.json", false);
    assert_selects(&repo, "libs/util.ts", APP_TEST);
}

#[test]
fn package_name_extends_base_config_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base.json", false);
    assert_selects(&repo, "packages/tsconfig/base.json", APP_TEST);
}

#[test]
fn linked_package_extends_alias_target_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base.json", true);
    assert_selects(&repo, "libs/util.ts", APP_TEST);
}

#[test]
fn linked_package_extends_base_config_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base.json", true);
    assert_selects(&repo, "packages/tsconfig/base.json", APP_TEST);
}

#[test]
fn package_subpath_without_json_extension_alias_target_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base", false);
    assert_selects(&repo, "libs/util.ts", APP_TEST);
}

#[test]
fn package_subpath_without_json_extension_base_config_selects_the_test() {
    let repo = package_extends("@scope/tsconfig/base", false);
    assert_selects(&repo, "packages/tsconfig/base.json", APP_TEST);
}

#[test]
fn package_exports_extends_alias_target_selects_the_test() {
    assert_selects(&package_with_exports(), "libs/util.ts", APP_TEST);
}

#[test]
fn package_exports_extends_base_config_selects_the_test() {
    let repo = package_with_exports();
    assert_selects(&repo, "packages/tsconfig/configs/base.json", APP_TEST);
}

#[test]
fn array_extends_alias_target_selects_the_test() {
    assert_selects(&array_extends(), "libs/util.ts", APP_TEST);
}

#[test]
fn array_extends_first_config_selects_the_test() {
    assert_selects(&array_extends(), "strict.json", APP_TEST);
}

#[test]
fn array_extends_second_config_selects_the_test() {
    assert_selects(&array_extends(), "aliases.json", APP_TEST);
}

#[test]
fn base_url_in_extended_file_alias_target_selects_the_test() {
    assert_selects(&base_url_in_extended(), "src-root/libs/util.ts", APP_TEST);
}

#[test]
fn base_url_in_extended_file_base_config_selects_the_test() {
    assert_selects(&base_url_in_extended(), "config/base.json", APP_TEST);
}

#[test]
fn base_url_only_in_extended_file_target_selects_the_test() {
    assert_selects(
        &base_url_only_in_extended(),
        "src-root/libs/util.ts",
        APP_TEST,
    );
}

#[test]
fn base_url_only_in_extended_file_base_config_selects_the_test() {
    assert_selects(&base_url_only_in_extended(), "config/base.json", APP_TEST);
}

#[test]
fn config_dir_in_paths_resolves_from_the_extending_config() {
    let repo = config_dir_in_paths();
    assert_selects(&repo, "packages/app/lib/util.ts", APP_TEST);
    assert_selects(&repo, "packages/web/lib/util.ts", WEB_TEST);
}

#[test]
fn config_dir_in_paths_base_config_selects_both_tests() {
    let repo = config_dir_in_paths();
    assert_selects(&repo, "config/base.json", APP_TEST);
    assert_selects(&repo, "config/base.json", WEB_TEST);
}

#[test]
fn config_dir_in_base_url_resolves_from_the_extending_config() {
    let repo = config_dir_in_base_url();
    assert_selects(&repo, "packages/app/src/lib/util.ts", APP_TEST);
    assert_selects(&repo, "packages/web/src/lib/util.ts", WEB_TEST);
}

#[test]
fn config_dir_in_base_url_base_config_selects_both_tests() {
    let repo = config_dir_in_base_url();
    assert_selects(&repo, "config/base.json", APP_TEST);
    assert_selects(&repo, "config/base.json", WEB_TEST);
}

#[test]
fn chain_of_two_extends_alias_target_selects_the_test() {
    assert_selects(&chain_of_two(), "libs/util.ts", APP_TEST);
}

#[test]
fn chain_of_two_extends_middle_config_selects_the_test() {
    assert_selects(&chain_of_two(), "config/mid.json", APP_TEST);
}

#[test]
fn chain_of_two_extends_root_config_selects_the_test() {
    assert_selects(&chain_of_two(), "tsconfig.base.json", APP_TEST);
}

#[test]
fn package_chain_inner_config_selects_the_test() {
    let repo = package_chain();
    assert_selects(&repo, "libs/util.ts", APP_TEST);
    assert_selects(&repo, "packages/tsconfig/base.json", APP_TEST);
    assert_selects(&repo, "packages/tsconfig/core.json", APP_TEST);
}

#[test]
fn control_file_the_alias_does_not_name_selects_nothing() {
    assert_skips(&relative_extends(), "libs/other.ts", APP_TEST);
    assert_skips(&array_extends(), "libs/other.ts", APP_TEST);
    assert_skips(&chain_of_two(), "libs/other.ts", APP_TEST);
    let linked = package_extends("@scope/tsconfig/base.json", true);
    assert_skips(&linked, "libs/other.ts", APP_TEST);
}

#[test]
fn control_package_without_the_alias_is_not_selected_by_the_target() {
    let repo = relative_extends();
    assert_skips(&repo, "libs/util.ts", PLAIN_TEST);
    let package = package_extends("@scope/tsconfig/base.json", false);
    assert_skips(&package, "libs/util.ts", PLAIN_TEST);
}

#[test]
fn control_package_without_the_alias_is_not_selected_by_the_base_config() {
    let repo = package_extends("@scope/tsconfig/base.json", false);
    assert_skips(&repo, "packages/tsconfig/base.json", PLAIN_TEST);
}

#[test]
fn control_config_dir_target_of_the_other_package_selects_nothing() {
    let paths = config_dir_in_paths();
    assert_skips(&paths, "packages/app/lib/util.ts", WEB_TEST);
    assert_skips(&paths, "packages/web/lib/util.ts", APP_TEST);
    assert_skips(&paths, "config/lib/util.ts", APP_TEST);
    assert_skips(&paths, "packages/app/lib/other.ts", APP_TEST);
    let base_url = config_dir_in_base_url();
    assert_skips(&base_url, "packages/app/src/lib/util.ts", WEB_TEST);
    assert_skips(&base_url, "packages/app/src/lib/other.ts", APP_TEST);
}

#[test]
fn control_base_url_target_outside_the_base_url_selects_nothing() {
    assert_skips(&base_url_in_extended(), "libs/util.ts", APP_TEST);
    assert_skips(&base_url_in_extended(), "src-root/libs/other.ts", APP_TEST);
    assert_skips(
        &base_url_only_in_extended(),
        "src-root/libs/other.ts",
        APP_TEST,
    );
}
