#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const UNIT_TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";
const BROKEN_UNIT_TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn broken() {\n        assert_eq!(1, 2);\n    }\n}\n";

const ROOT_FILTER: &str = "package(m) & binary(it) | package(rootpkg) & test(/^dep::/)";

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("directory");
    std::fs::write(path, content).expect("file");
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository(files: &[(String, String)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        write(&repository.path().join(path), content);
    }
    git(repository.path(), &["init", "-q", "--initial-branch=main"]);
    git(repository.path(), &["add", "-A"]);
    git(repository.path(), &["commit", "-qm", "base"]);
    repository
}

fn member_folder_repository(files: &[(String, String)]) -> (TempDir, PathBuf) {
    let parent = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        write(&parent.path().join(path), content);
    }
    let folder = parent.path().join("a");
    git(&folder, &["init", "-q", "--initial-branch=main"]);
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "base"]);
    (parent, folder)
}

fn root_workspace() -> Vec<(String, String)> {
    vec![
        (
            "Cargo.toml".into(),
            manifest("rootpkg", "\n[workspace]\nmembers = [\"crates/m\"]\n"),
        ),
        ("src/lib.rs".into(), "pub mod dep;\n".into()),
        (
            "src/dep.rs".into(),
            format!("pub fn value() -> u32 {{\n    1\n}}\n{UNIT_TESTS}"),
        ),
        (
            "crates/m/Cargo.toml".into(),
            manifest("m", "\n[dependencies]\nrootpkg = { path = \"../..\" }\n"),
        ),
        ("crates/m/src/lib.rs".into(), String::new()),
        (
            "crates/m/tests/it.rs".into(),
            "use rootpkg::dep;\n\n#[test]\nfn broken() {\n    assert_eq!(dep::value(), 2);\n}\n"
                .into(),
        ),
    ]
}

fn virtual_workspace(extra: &str) -> Vec<(String, String)> {
    let mut files = vec![(
        "Cargo.toml".to_string(),
        format!("[workspace]\nresolver = \"2\"\nmembers = [\"crates/a\", \"crates/b\"]\n{extra}"),
    )];
    for (name, tests) in [("a", UNIT_TESTS), ("b", BROKEN_UNIT_TESTS)] {
        files.push((format!("crates/{name}/Cargo.toml"), manifest(name, "")));
        files.push((
            format!("crates/{name}/src/lib.rs"),
            "pub mod dep;\n".to_string(),
        ));
        files.push((
            format!("crates/{name}/src/dep.rs"),
            format!("pub fn value() {{}}\n{tests}"),
        ));
    }
    files
}

fn single_package() -> Vec<(String, String)> {
    vec![
        ("Cargo.toml".into(), manifest("solo", "")),
        ("src/lib.rs".into(), "pub mod dep;\n".into()),
        (
            "src/dep.rs".into(),
            format!("pub fn value() {{}}\n{UNIT_TESTS}"),
        ),
    ]
}

fn parent_workspace(broken_sibling: bool) -> Vec<(String, String)> {
    let sibling = if broken_sibling {
        "pub fn broken() -> u32 {\n    \"text\"\n}\n"
    } else {
        "pub fn fine() {}\n"
    };
    vec![
        (
            "Cargo.toml".into(),
            "[workspace]\nresolver = \"2\"\nmembers = [\"a\", \"b\"]\n".into(),
        ),
        ("a/Cargo.toml".into(), manifest("a", "")),
        ("a/src/lib.rs".into(), "pub mod dep;\n".into()),
        (
            "a/src/dep.rs".into(),
            format!("pub fn value() {{}}\n{UNIT_TESTS}"),
        ),
        ("b/Cargo.toml".into(), manifest("b", "")),
        ("b/src/lib.rs".into(), sibling.into()),
    ]
}

fn run_with_fake_cargo(root: &Path, args: &[&str]) -> Output {
    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(args)
        .env("PATH", path)
        .current_dir(root)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn run_with_real_cargo(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(args)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("CARGO_NET_OFFLINE", "true")
        .current_dir(root)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn real_nextest_enabled() -> bool {
    std::env::var_os("SOLL_REAL_NEXTEST").is_some()
}

fn command_line(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .split(' ')
        .map(|word| match word.split_once('#') {
            Some((source, name)) if source.starts_with("path+file://") => name,
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn assert_command(output: &Output, expected: &str) {
    assert_eq!(command_line(output), expected, "{}", stderr_of(output));
}

fn filtered(flags: &str, filter: &str, user_args: &str) -> String {
    format!("fake-cargo nextest run {flags}--no-tests=pass -E {filter}{user_args}")
}

fn root_change_with(extra: &[&str]) -> Output {
    let repository = repository(&root_workspace());
    let mut args = vec!["--changed", "src/dep.rs"];
    args.extend_from_slice(extra);
    run_with_fake_cargo(repository.path(), &args)
}

fn root_change_with_user_args(user_args: &[&str]) -> Output {
    let repository = repository(&root_workspace());
    let mut args = vec!["--changed", "src/dep.rs", "--"];
    args.extend_from_slice(user_args);
    run_with_fake_cargo(repository.path(), &args)
}

#[test]
fn a_source_change_in_a_workspace_with_a_root_package_covers_the_workspace() {
    let output = root_change_with(&[]);

    assert_command(&output, &filtered("--workspace ", ROOT_FILTER, ""));
}

#[test]
fn a_manifest_change_with_a_source_change_covers_the_workspace() {
    let output = root_change_with(&["--changed", "Cargo.toml"]);

    assert_command(&output, &filtered("--workspace ", ROOT_FILTER, ""));
}

#[test]
fn a_lockfile_change_with_a_source_change_covers_the_workspace() {
    let output = root_change_with(&["--changed", "Cargo.lock"]);

    assert_command(&output, &filtered("--workspace ", ROOT_FILTER, ""));
}

#[test]
fn a_manifest_change_that_is_not_a_build_input_selects_no_test_and_runs_no_nextest() {
    let repository = repository(&root_workspace());
    let manifest_path = repository.path().join("Cargo.toml");
    let manifest_text = std::fs::read_to_string(&manifest_path).expect("a manifest");
    write(&manifest_path, &format!("# note\n{manifest_text}"));

    let output = run_with_fake_cargo(repository.path(), &["--changed", "Cargo.toml"]);

    assert_command(&output, "");
    assert!(
        stderr_of(&output).contains("0 affected, 2 skipped (of 2 test targets)"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_package_flag_of_the_user_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["-p", "m"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " -p m"));
}

#[test]
fn a_short_package_flag_with_the_name_attached_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["-pm"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " -pm"));
}

#[test]
fn a_long_package_flag_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["--package", "m"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " --package m"));
}

#[test]
fn a_long_package_flag_with_an_equals_sign_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["--package=m"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " --package=m"));
}

#[test]
fn a_workspace_flag_of_the_user_is_not_repeated() {
    let output = root_change_with_user_args(&["--workspace"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " --workspace"));
}

#[test]
fn an_all_flag_of_the_user_is_not_repeated() {
    let output = root_change_with_user_args(&["--all"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " --all"));
}

#[test]
fn a_lone_exclude_flag_of_the_user_adds_the_workspace_flag_to_a_filtered_run() {
    let output = root_change_with_user_args(&["--exclude", "m"]);

    assert_command(
        &output,
        &filtered("--workspace ", ROOT_FILTER, " --exclude m"),
    );
}

#[test]
fn a_lone_exclude_flag_with_an_equals_sign_adds_the_workspace_flag_to_a_filtered_run() {
    let output = root_change_with_user_args(&["--exclude=m"]);

    assert_command(
        &output,
        &filtered("--workspace ", ROOT_FILTER, " --exclude=m"),
    );
}

#[test]
fn an_exclude_flag_with_a_workspace_flag_of_the_user_does_not_repeat_the_workspace_flag() {
    let output = root_change_with_user_args(&["--workspace", "--exclude", "m"]);

    assert_command(
        &output,
        &filtered("", ROOT_FILTER, " --workspace --exclude m"),
    );
}

#[test]
fn an_exclude_flag_with_an_all_flag_of_the_user_does_not_repeat_the_workspace_flag() {
    let output = root_change_with_user_args(&["--exclude=m", "--all"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " --exclude=m --all"));
}

#[test]
fn a_lone_exclude_flag_adds_the_workspace_flag_to_the_full_suite_fallback() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "--exclude", "m"],
    );

    assert_command(&output, "fake-cargo nextest run --workspace --exclude m");
}

#[test]
fn a_lone_exclude_flag_with_an_equals_sign_adds_the_workspace_flag_to_the_full_suite_fallback() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "--exclude=m"],
    );

    assert_command(&output, "fake-cargo nextest run --workspace --exclude=m");
}

#[test]
fn an_exclude_flag_with_a_workspace_flag_of_the_user_does_not_repeat_it_in_the_fallback() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &[
            "--base",
            "no-such-ref",
            "--",
            "--exclude",
            "m",
            "--workspace",
        ],
    );

    assert_command(&output, "fake-cargo nextest run --exclude m --workspace");
}

#[test]
fn an_exclude_flag_with_an_all_flag_of_the_user_does_not_repeat_the_workspace_flag_in_the_fallback()
{
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "--all", "--exclude=m"],
    );

    assert_command(&output, "fake-cargo nextest run --all --exclude=m");
}

#[test]
fn a_package_flag_with_an_exclude_flag_of_the_user_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["-p", "m", "--exclude", "x"]);

    assert_command(&output, &filtered("", ROOT_FILTER, " -p m --exclude x"));
}

#[test]
fn a_package_flag_with_an_exclude_flag_of_the_user_keeps_the_choice_in_the_fallback() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "-p", "m", "--exclude", "x"],
    );

    assert_command(&output, "fake-cargo nextest run -p m --exclude x");
}

#[test]
fn a_single_package_repository_keeps_the_command_with_a_lone_exclude_flag_in_a_filtered_run() {
    let repository = repository(&single_package());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--changed", "src/dep.rs", "--", "--exclude", "x"],
    );

    assert_command(
        &output,
        &filtered("", "package(solo) & test(/^dep::/)", " --exclude x"),
    );
}

#[test]
fn a_single_package_repository_adds_the_workspace_flag_to_the_fallback_with_a_lone_exclude_flag() {
    let repository = repository(&single_package());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "--exclude", "x"],
    );

    assert_command(&output, "fake-cargo nextest run --workspace --exclude x");
}

#[test]
fn a_manifest_path_of_a_member_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["--manifest-path", "crates/m/Cargo.toml"]);

    assert_command(
        &output,
        &filtered("", ROOT_FILTER, " --manifest-path crates/m/Cargo.toml"),
    );
}

#[test]
fn a_manifest_path_of_a_member_with_an_equals_sign_keeps_the_choice_of_the_user() {
    let output = root_change_with_user_args(&["--manifest-path=crates/m/Cargo.toml"]);

    assert_command(
        &output,
        &filtered("", ROOT_FILTER, " --manifest-path=crates/m/Cargo.toml"),
    );
}

#[test]
fn a_manifest_path_of_the_root_manifest_still_covers_the_workspace() {
    let output = root_change_with_user_args(&["--manifest-path", "Cargo.toml"]);

    assert_command(
        &output,
        &filtered("--workspace ", ROOT_FILTER, " --manifest-path Cargo.toml"),
    );
}

#[test]
fn a_package_name_after_the_filter_separator_is_not_a_package_flag() {
    let output = root_change_with_user_args(&["--", "-p"]);

    assert_command(&output, &filtered("--workspace ", ROOT_FILTER, " -- -p"));
}

#[test]
fn the_full_suite_fallback_keeps_a_package_flag_of_the_user() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "-p", "m"],
    );

    assert_command(&output, "fake-cargo nextest run -p m");
}

#[test]
fn the_full_suite_fallback_keeps_a_manifest_path_of_a_member() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(
        repository.path(),
        &[
            "--base",
            "no-such-ref",
            "--",
            "--manifest-path=crates/m/Cargo.toml",
        ],
    );

    assert_command(
        &output,
        "fake-cargo nextest run --manifest-path=crates/m/Cargo.toml",
    );
}

#[test]
fn the_full_suite_fallback_without_a_package_flag_covers_the_workspace() {
    let repository = repository(&root_workspace());

    let output = run_with_fake_cargo(repository.path(), &["--base", "no-such-ref"]);

    assert_command(&output, "fake-cargo nextest run --workspace");
}

#[test]
fn a_virtual_workspace_gets_no_package_argument() {
    let repository = repository(&virtual_workspace(""));

    let output = run_with_fake_cargo(repository.path(), &["--changed", "crates/b/src/dep.rs"]);

    assert_command(&output, &filtered("", "package(b) & test(/^dep::/)", ""));
}

#[test]
fn a_single_package_repository_keeps_the_command_without_a_workspace_flag() {
    let repository = repository(&single_package());

    let output = run_with_fake_cargo(repository.path(), &["--changed", "src/dep.rs"]);

    assert_command(&output, &filtered("", "package(solo) & test(/^dep::/)", ""));
}

#[test]
fn a_member_folder_of_a_parent_workspace_keeps_the_command_without_a_workspace_flag() {
    let (_parent, folder) = member_folder_repository(&parent_workspace(false));

    let output = run_with_fake_cargo(&folder, &["--changed", "src/dep.rs"]);

    assert_command(&output, &filtered("", "package(a) & test(/^dep::/)", ""));
}

#[test]
fn the_exclude_flag_of_soll_still_covers_the_workspace() {
    let repository = repository(&single_package());

    let output = run_with_fake_cargo(
        repository.path(),
        &["--changed", "src/dep.rs", "--exclude", "other"],
    );

    assert_command(
        &output,
        &filtered(
            "--workspace --exclude other ",
            "package(solo) & test(/^dep::/)",
            "",
        ),
    );
}

#[test]
fn a_filtered_run_of_a_reused_build_adds_no_package_argument() {
    for user_args in [
        ["--archive-file", "x.tar.zst"].as_slice(),
        &["--archive-file=x.tar.zst"],
        &["--binaries-metadata", "b.json"],
    ] {
        let output = root_change_with_user_args(user_args);

        assert_command(
            &output,
            &filtered("", ROOT_FILTER, &format!(" {}", user_args.join(" "))),
        );
    }
}

#[test]
fn a_package_flag_joined_to_other_flags_keeps_the_choice_of_the_user() {
    for flags in ["-rp", "-vp"] {
        let output = root_change_with_user_args(&[flags, "m"]);

        assert_command(&output, &filtered("", ROOT_FILTER, &format!(" {flags} m")));
    }
}

#[test]
fn the_exclude_flag_of_soll_keeps_the_workspace_flag_in_a_workspace() {
    let output = root_change_with(&["--exclude", "m"]);

    assert_command(
        &output,
        &filtered(
            "--workspace --exclude m ",
            "package(rootpkg) & test(/^dep::/)",
            "",
        ),
    );
}

#[test]
fn a_real_run_keeps_the_tests_that_feature_unification_would_compile_out() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&[
        (
            "Cargo.toml".into(),
            manifest(
                "rootpkg",
                "\n[features]\nstrict = []\n\n[workspace]\nresolver = \"2\"\nmembers = [\"crates/m\"]\n",
            ),
        ),
        ("src/lib.rs".into(), "pub mod dep;\n".into()),
        (
            "src/dep.rs".into(),
            "pub fn value() -> u32 {\n    1\n}\n\n#[cfg(all(test, not(feature = \"strict\")))]\nmod tests {\n    #[test]\n    fn lenient() {\n        assert_eq!(super::value(), 2);\n    }\n}\n"
                .into(),
        ),
        (
            "crates/m/Cargo.toml".into(),
            manifest(
                "m",
                "\n[dependencies]\nrootpkg = { path = \"../..\", features = [\"strict\"] }\n",
            ),
        ),
        ("crates/m/src/lib.rs".into(), String::new()),
    ]);
    write(
        &repository.path().join("src/dep.rs"),
        "pub fn value() -> u32 {\n    3\n}\n\n#[cfg(all(test, not(feature = \"strict\")))]\nmod tests {\n    #[test]\n    fn lenient() {\n        assert_eq!(super::value(), 2);\n    }\n}\n",
    );

    let output = run_with_real_cargo(repository.path(), &["--changed", "src/dep.rs"]);

    let stderr = stderr_of(&output);
    assert!(stderr.contains("FAIL"), "{stderr}");
    assert!(stderr.contains("tests::lenient"), "{stderr}");
}

#[test]
fn a_real_run_of_a_root_package_workspace_runs_the_tests_of_the_member_after_a_source_change() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&root_workspace());
    write(
        &repository.path().join("src/dep.rs"),
        &format!("pub fn value() -> u32 {{\n    3\n}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(repository.path(), &["--changed", "src/dep.rs"]);

    let stderr = stderr_of(&output);
    assert!(stderr.contains("FAIL"), "{stderr}");
    assert!(stderr.contains("m::it broken"), "{stderr}");
    assert_eq!(output.status.code(), Some(100), "{stderr}");
}

#[test]
fn a_real_run_of_a_root_package_workspace_runs_the_tests_of_the_member_after_a_profile_change() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&root_workspace());
    write(
        &repository.path().join("Cargo.toml"),
        &manifest(
            "rootpkg",
            "\n[workspace]\nmembers = [\"crates/m\"]\n\n[profile.dev]\nopt-level = 1\n",
        ),
    );
    write(
        &repository.path().join("src/dep.rs"),
        &format!("pub fn value() -> u32 {{\n    3\n}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(
        repository.path(),
        &["--changed", "Cargo.toml", "--changed", "src/dep.rs"],
    );

    let stderr = stderr_of(&output);
    assert!(stderr.contains("m::it broken"), "{stderr}");
    assert_eq!(output.status.code(), Some(100), "{stderr}");
}

#[test]
fn a_real_run_with_default_members_runs_a_member_outside_the_default_members() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&virtual_workspace("default-members = [\"crates/a\"]\n"));
    write(
        &repository.path().join("crates/b/src/dep.rs"),
        &format!("pub fn value() {{}}\npub fn other() {{}}\n{BROKEN_UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(repository.path(), &["--changed", "crates/b/src/dep.rs"]);

    let stderr = stderr_of(&output);
    assert!(stderr.contains("b dep::tests::broken"), "{stderr}");
    assert_eq!(output.status.code(), Some(100), "{stderr}");
}

#[test]
fn a_real_run_of_a_member_folder_does_not_build_a_broken_sibling_of_the_parent_workspace() {
    if !real_nextest_enabled() {
        return;
    }
    let (_parent, folder) = member_folder_repository(&parent_workspace(true));
    write(
        &folder.join("src/dep.rs"),
        &format!("pub fn value() {{}}\npub fn other() {{}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(&folder, &["--changed", "src/dep.rs"]);

    let stderr = stderr_of(&output);
    assert!(stderr.contains("a dep::tests::works"), "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}

#[test]
fn a_virtual_workspace_lists_the_same_tests_with_and_without_the_workspace_flag() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&virtual_workspace(""));
    let filter = "package(b) & test(/^dep::/)";
    let list = |extra: &[&str]| {
        let output = Command::new("cargo")
            .args(["nextest", "list", "--offline"])
            .args(extra)
            .args(["-E", filter])
            .env("CARGO_TARGET_DIR", repository.path().join("target"))
            .current_dir(repository.path())
            .output()
            .expect("spawn cargo nextest list");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    };

    let without = list(&[]);
    let with = list(&["--workspace"]);

    assert_eq!(without, with);
    assert!(with.contains("dep::tests::broken"), "{with}");
}

#[test]
fn a_real_filtered_run_with_a_lone_exclude_flag_runs_the_workspace_without_the_excluded_package() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&virtual_workspace(""));
    write(
        &repository.path().join("crates/a/src/dep.rs"),
        &format!("pub fn value() {{}}\npub fn other() {{}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(
        repository.path(),
        &["--changed", "crates/a/src/dep.rs", "--", "--exclude", "b"],
    );

    let stderr = stderr_of(&output);
    assert!(stderr.contains("a dep::tests::works"), "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}

#[test]
fn a_real_fallback_run_with_a_lone_exclude_flag_runs_the_workspace_without_the_excluded_package() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&virtual_workspace(""));

    let output = run_with_real_cargo(
        repository.path(),
        &["--base", "no-such-ref", "--", "--exclude", "b"],
    );

    let stderr = stderr_of(&output);
    assert!(stderr.contains("a dep::tests::works"), "{stderr}");
    assert!(!stderr.contains("broken"), "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}

#[test]
fn a_cargo_metadata_file_alone_is_no_reused_build() {
    let output = root_change_with_user_args(&["--cargo-metadata", "metadata.json"]);

    assert_command(
        &output,
        &filtered(
            "--workspace ",
            ROOT_FILTER,
            " --cargo-metadata metadata.json",
        ),
    );
}

#[test]
fn the_exclude_flag_of_soll_stays_with_a_package_flag_of_the_user() {
    let output = root_change_with(&["--exclude", "x", "--", "-p", "m"]);

    assert_command(
        &output,
        &filtered("--workspace --exclude x ", ROOT_FILTER, " -p m"),
    );
}

#[test]
fn the_exclude_flag_of_soll_stays_with_a_member_manifest_of_the_user() {
    let output = root_change_with(&[
        "--exclude",
        "x",
        "--",
        "--manifest-path",
        "crates/m/Cargo.toml",
    ]);

    assert_command(
        &output,
        &filtered(
            "--workspace --exclude x ",
            ROOT_FILTER,
            " --manifest-path crates/m/Cargo.toml",
        ),
    );
}

#[test]
fn a_real_run_with_a_feature_of_an_unchanged_package_passes() {
    if !real_nextest_enabled() {
        return;
    }
    let mut files = virtual_workspace("");
    for (path, content) in &mut files {
        if path == "crates/b/Cargo.toml" {
            content.push_str("\n[features]\nintegration = []\n");
        }
    }
    let repository = repository(&files);
    write(
        &repository.path().join("crates/a/src/dep.rs"),
        &format!("pub fn value() {{}}\n\npub fn other() {{}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(
        repository.path(),
        &[
            "--changed",
            "crates/a/src/dep.rs",
            "--",
            "--features",
            "integration",
        ],
    );

    assert!(output.status.success(), "{}", stderr_of(&output));
}

#[test]
fn a_real_run_with_an_excluded_package_and_a_package_choice_passes() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&virtual_workspace(""));
    write(
        &repository.path().join("crates/a/src/dep.rs"),
        &format!("pub fn value() {{}}\n\npub fn other() {{}}\n{UNIT_TESTS}"),
    );

    let output = run_with_real_cargo(
        repository.path(),
        &[
            "--changed",
            "crates/a/src/dep.rs",
            "--exclude",
            "b",
            "--",
            "-p",
            "a",
        ],
    );

    assert!(output.status.success(), "{}", stderr_of(&output));
}

#[test]
fn a_member_in_the_default_members_gets_no_package_argument() {
    let repository = repository(&virtual_workspace("default-members = [\"crates/a\"]\n"));

    let output = run_with_fake_cargo(repository.path(), &["--changed", "crates/a/src/dep.rs"]);

    assert_command(&output, &filtered("", "package(a) & test(/^dep::/)", ""));
}

#[test]
fn a_member_outside_the_default_members_adds_the_workspace_flag() {
    let repository = repository(&virtual_workspace("default-members = [\"crates/a\"]\n"));

    let output = run_with_fake_cargo(repository.path(), &["--changed", "crates/b/src/dep.rs"]);

    assert_command(
        &output,
        &filtered("--workspace ", "package(b) & test(/^dep::/)", ""),
    );
}

#[test]
fn a_root_and_a_member_in_the_default_members_get_no_package_argument() {
    let files: Vec<(String, String)> = root_workspace()
        .into_iter()
        .map(|(path, content)| {
            let content = content.replace(
                "members = [\"crates/m\"]\n",
                "members = [\"crates/m\"]\ndefault-members = [\".\", \"crates/*\"]\n",
            );
            (path, content)
        })
        .collect();
    let repository = repository(&files);

    let output = run_with_fake_cargo(repository.path(), &["--changed", "src/dep.rs"]);

    assert_command(&output, &filtered("", ROOT_FILTER, ""));
}

fn workspace_where_a_dependent_enables_a_feature(
    features: &str,
    dependency: &str,
) -> Vec<(String, String)> {
    let mut files = virtual_workspace("");
    for (path, content) in &mut files {
        match path.as_str() {
            "crates/a/Cargo.toml" => content.push_str(features),
            "crates/b/Cargo.toml" => content.push_str(dependency),
            "crates/a/src/dep.rs" => {
                *content = "pub fn value() {}\n\n#[cfg(all(test, feature = \"extra\"))]\nmod tests {\n    #[test]\n    fn extra_only() {\n        assert_eq!(1, 2);\n    }\n}\n".to_string();
            }
            "crates/b/src/lib.rs" | "crates/b/src/dep.rs" => content.clear(),
            _ => {}
        }
    }
    files
}

fn run_after_a_change_of_a(repository: &TempDir, user_args: &[&str]) -> Output {
    let path = repository.path().join("crates/a/src/dep.rs");
    let content = std::fs::read_to_string(&path).expect("source");
    write(
        &path,
        &content.replace("value() {}", "value() {}\npub fn other() {}"),
    );
    let mut args = vec!["--changed", "crates/a/src/dep.rs", "--"];
    args.extend_from_slice(user_args);
    run_with_real_cargo(repository.path(), &args)
}

#[test]
fn a_real_run_compiles_a_feature_that_a_dependent_enables() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&workspace_where_a_dependent_enables_a_feature(
        "\n[features]\nextra = []\n",
        "\n[dependencies]\na = { path = \"../a\", features = [\"extra\"] }\n",
    ));

    let output = run_after_a_change_of_a(&repository, &[]);

    assert!(
        stderr_of(&output).contains("extra_only"),
        "{}",
        stderr_of(&output)
    );
    assert!(!output.status.success(), "{}", stderr_of(&output));
}

#[test]
fn a_real_run_without_default_features_keeps_a_feature_that_a_dependent_enables() {
    if !real_nextest_enabled() {
        return;
    }
    let repository = repository(&workspace_where_a_dependent_enables_a_feature(
        "\n[features]\ndefault = [\"extra\"]\nextra = []\n",
        "\n[dependencies]\na = { path = \"../a\" }\n",
    ));

    let output = run_after_a_change_of_a(&repository, &["--no-default-features"]);

    assert!(
        stderr_of(&output).contains("extra_only"),
        "{}",
        stderr_of(&output)
    );
    assert!(!output.status.success(), "{}", stderr_of(&output));
}
