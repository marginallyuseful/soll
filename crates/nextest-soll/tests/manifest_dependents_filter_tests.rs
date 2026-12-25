#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use tempfile::TempDir;

const ROOT: &str = "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n\n[workspace.dependencies]\ncorex = { path = \"crates/corex\" }\n";

const PATCH_HIDDEN: &str = "[patch.crates-io]\nhidden = { path = \"vendor/hidden\" }\n";

const COREX_MANIFEST: &str = "[package]\nname = \"corex\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\ndescription = \"alpha\"\n";

const COREX_BUILD: &str = "fn main() {\n    println!(\"cargo:rustc-env=CORE_MODE=a\");\n}\n";

const COREX_LIB: &str = "pub const MODE: &str = env!(\"CORE_MODE\");\npub const DESCRIPTION: &str = env!(\"CARGO_PKG_DESCRIPTION\");\n";

fn manifest(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{dependencies}"
    )
}

fn test_of(name: &str, call: &str) -> String {
    format!("#[test]\nfn {name}_sees_the_mode() {{\n    assert_eq!({call}, \"a\");\n}}\n")
}

fn package(name: &str, dependencies: &str, lib: &str, test_call: &str) -> Vec<(String, String)> {
    vec![
        (
            format!("crates/{name}/Cargo.toml"),
            manifest(name, dependencies),
        ),
        (format!("crates/{name}/src/lib.rs"), lib.to_string()),
        (
            format!("crates/{name}/tests/{name}_it.rs"),
            test_of(name, test_call),
        ),
    ]
}

fn fixture() -> Vec<(String, String)> {
    let path_dependency = "[dependencies]\ncorex = { path = \"../corex\" }\n";
    let mut files = vec![
        ("Cargo.toml".to_string(), ROOT.to_string()),
        (
            "crates/corex/Cargo.toml".to_string(),
            COREX_MANIFEST.to_string(),
        ),
        ("crates/corex/build.rs".to_string(), COREX_BUILD.to_string()),
        ("crates/corex/src/lib.rs".to_string(), COREX_LIB.to_string()),
        (
            "crates/corex/tests/corex_it.rs".to_string(),
            test_of("corex", "corex::MODE"),
        ),
    ];
    files.extend(package(
        "mid",
        path_dependency,
        "use corex::MODE;\n\npub fn mode() -> &'static str {\n    MODE\n}\n",
        "mid::mode()",
    ));
    files.extend(package(
        "top",
        "[dependencies]\ncorex = { path = \"../corex\" }\nmid = { path = \"../mid\" }\n",
        "pub fn mode() -> &'static str {\n    corex::MODE\n}\n",
        "top::mode()",
    ));
    files.extend(package(
        "leaf",
        "[dependencies]\ntop = { path = \"../top\" }\n",
        "pub fn mode() -> &'static str {\n    top::mode()\n}\n",
        "leaf::mode()",
    ));
    files.extend(package(
        "devonly",
        "[dev-dependencies]\ncorex = { path = \"../corex\" }\n",
        "pub fn nothing() {}\n",
        "corex::MODE",
    ));
    files.extend(package(
        "renamed",
        "[dependencies]\ncore_alias = { package = \"corex\", path = \"../corex\" }\n",
        "pub fn mode() -> &'static str {\n    core_alias::MODE\n}\n",
        "renamed::mode()",
    ));
    files.extend(package(
        "inherited",
        "[dependencies]\ncorex = { workspace = true }\n",
        "pub fn mode() -> &'static str {\n    corex::MODE\n}\n",
        "inherited::mode()",
    ));
    files.extend(package(
        "targeted",
        "[target.'cfg(unix)'.dependencies]\ncorex = { path = \"../corex\" }\n",
        "pub fn mode() -> &'static str {\n    corex::MODE\n}\n",
        "targeted::mode()",
    ));
    files.extend(package(
        "builder",
        "[build-dependencies]\ncorex = { path = \"../corex\" }\n",
        "pub fn nothing() {}\n",
        "\"a\"",
    ));
    files.extend(package(
        "patched",
        "[dependencies]\ncorex = \"0.1\"\n",
        "pub fn mode() -> &'static str {\n    corex::MODE\n}\n",
        "patched::mode()",
    ));
    files.extend(package(
        "plain",
        "",
        "pub fn mode() -> &'static str {\n    \"a\"\n}\n",
        "plain::mode()",
    ));
    files
}

fn git(root: &std::path::Path, args: &[&str]) {
    let output = Command::new("git")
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

fn write(root: &std::path::Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn commit_all(root: &std::path::Path, message: &str) {
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", message]);
}

fn init_repository(root: &std::path::Path, files: &[(String, String)]) {
    for (file, content) in files {
        write(root, file, content);
    }
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    commit_all(root, "init");
}

fn content_of(files: &[(String, String)], path: &str) -> String {
    files
        .iter()
        .rev()
        .find(|(file, _)| file == path)
        .map(|(_, content)| content.clone())
        .expect("the path is in the fixture")
}

fn edit(root: &std::path::Path, files: &[(String, String)], path: &str, from: &str, to: &str) {
    let before = content_of(files, path);
    assert!(before.contains(from), "{from} is not in {path}");
    write(root, path, &before.replacen(from, to, 1));
}

fn run_filter(root: &std::path::Path, changed: &[&str]) -> Output {
    run_filter_with(root, changed, &[])
}

fn run_filter_with(root: &std::path::Path, changed: &[&str], args: &[&str]) -> Output {
    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    std::fs::write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n").expect("fake cargo");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let search_path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"));
    for path in changed {
        command.args(["--changed", path]);
    }
    command
        .args(args)
        .env("PATH", search_path)
        .current_dir(root)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn filter_after_edit(
    extra: &[(String, String)],
    path: &str,
    from: &str,
    to: &str,
) -> (String, String) {
    let mut files = fixture();
    files.extend(extra.iter().cloned());
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    init_repository(root, &files);
    edit(root, &files, path, from, to);
    let output = run_filter(root, &[path]);
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn description_change(extra: &[(String, String)]) -> (String, String) {
    filter_after_edit(
        extra,
        "crates/corex/Cargo.toml",
        "description = \"alpha\"",
        "description = \"beta\"",
    )
}

fn assert_selected(line: &str, stderr: &str, name: &str) {
    let term = format!("package({name}) & binary({name}_it)");
    assert!(
        line.contains(&term),
        "{term} is missing in {line:?}\n{stderr}"
    );
}

#[test]
fn a_changed_description_selects_the_dependent_that_names_the_crate_by_a_qualified_path() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "corex");
    assert_selected(&line, &stderr, "mid");
    assert_selected(&line, &stderr, "top");
}

#[test]
fn a_changed_description_selects_a_transitive_dependent() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "leaf");
}

#[test]
fn a_changed_description_selects_a_dependent_with_a_dev_dependency() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "devonly");
}

#[test]
fn a_changed_description_selects_a_dependent_with_a_renamed_dependency() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "renamed");
}

#[test]
fn a_changed_description_selects_a_dependent_with_a_workspace_dependency() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "inherited");
}

#[test]
fn a_changed_description_selects_a_dependent_with_a_target_dependency() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "targeted");
}

#[test]
fn a_changed_description_selects_a_dependent_with_a_build_dependency() {
    let (line, stderr) = description_change(&[]);

    assert_selected(&line, &stderr, "builder");
}

#[test]
fn a_changed_description_selects_a_dependent_through_a_patch_path() {
    let extra = [root_with(
        "[patch.crates-io]\ncorex = { path = \"crates/corex\" }\n",
    )];

    let (line, stderr) = description_change(&extra);

    assert_selected(&line, &stderr, "patched");
}

#[test]
fn a_changed_description_selects_a_dependent_through_a_replace_path() {
    let mut extra = vec![(
        "Cargo.toml".to_string(),
        format!("{ROOT}\n[replace]\n\"corexr:0.1.0\" = {{ path = \"crates/corex\" }}\n"),
    )];
    extra.extend(package(
        "replaced",
        "[dependencies]\ncorexr = \"0.1\"\n",
        "pub fn mode() -> &'static str {\n    corexr::MODE\n}\n",
        "replaced::mode()",
    ));

    let (line, stderr) = description_change(&extra);

    assert_selected(&line, &stderr, "replaced");
}

#[test]
fn a_changed_description_selects_no_package_without_an_edge_to_the_member() {
    let (line, stderr) = description_change(&[]);

    assert!(!line.contains("package(plain)"), "{line:?}\n{stderr}");
}

#[test]
fn a_changed_build_script_selects_the_dependent_that_names_the_crate_by_a_qualified_path() {
    let (line, stderr) =
        filter_after_edit(&[], "crates/corex/build.rs", "CORE_MODE=a", "CORE_MODE=b");

    assert_selected(&line, &stderr, "corex");
    assert_selected(&line, &stderr, "top");
    assert_selected(&line, &stderr, "leaf");
    assert!(!line.contains("package(plain)"), "{line:?}\n{stderr}");
}

#[test]
fn an_unresolved_dependency_selects_every_package() {
    let broken = package(
        "broken",
        "[dependencies]\nghost = { path = \"../ghost\" }\n",
        "pub fn nothing() {}\n",
        "\"a\"",
    );

    let (line, stderr) = description_change(&broken);

    for name in ["corex", "top", "plain", "broken"] {
        assert_selected(&line, &stderr, name);
    }
}

#[test]
fn an_unresolved_workspace_dependency_selects_every_package() {
    let broken = package(
        "broken",
        "[dependencies]\nmissing = { workspace = true }\n",
        "pub fn nothing() {}\n",
        "\"a\"",
    );

    let (line, stderr) = description_change(&broken);

    for name in ["corex", "top", "plain", "broken"] {
        assert_selected(&line, &stderr, name);
    }
}

#[test]
fn a_committed_manifest_change_in_a_clone_without_a_parent_selects_every_package() {
    let files = fixture();
    let origin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    init_repository(origin.path(), &files);
    edit(
        origin.path(),
        &files,
        "Cargo.toml",
        "resolver = \"2\"",
        "resolver = \"1\"",
    );
    commit_all(origin.path(), "change");
    let clones = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let clone = clones.path().join("clone");
    let status = Command::new("git")
        .args(["clone", "-q", "--depth", "1"])
        .arg(format!("file://{}", origin.path().display()))
        .arg(&clone)
        .status()
        .expect("git clone runs");
    assert!(status.success());

    let output = run_filter(&clone, &["Cargo.toml"]);

    let line = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for name in ["corex", "top", "plain"] {
        assert_selected(&line, &stderr, name);
    }
}

fn root_with(section: &str) -> (String, String) {
    ("Cargo.toml".to_string(), format!("{ROOT}\n{section}"))
}

fn config(name: &str, content: &str) -> (String, String) {
    (format!(".cargo/{name}"), content.to_string())
}

fn hidden(dependencies: &str) -> Vec<(String, String)> {
    vec![
        (
            "vendor/hidden/Cargo.toml".to_string(),
            manifest("hidden", dependencies),
        ),
        (
            "vendor/hidden/build.rs".to_string(),
            "fn main() {}\n".to_string(),
        ),
        (
            "vendor/hidden/src/lib.rs".to_string(),
            "pub fn nothing() {}\n".to_string(),
        ),
    ]
}

fn hidden_version_change(extra: &[(String, String)]) -> (String, String) {
    filter_after_edit(
        extra,
        "vendor/hidden/Cargo.toml",
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    )
}

fn assert_every_package(line: &str, stderr: &str) {
    for name in ["corex", "top", "plain"] {
        assert_selected(line, stderr, name);
    }
}

#[test]
fn a_changed_replace_target_with_an_at_version_key_selects_every_package() {
    let extra = [root_with(
        "[replace]\n\"corexr@0.1.0\" = { path = \"crates/corex\" }\n",
    )];

    let (line, stderr) = description_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_patch_target_without_a_named_dependent_selects_every_package() {
    let mut extra = hidden("");
    extra.push(root_with(PATCH_HIDDEN));

    let (line, stderr) = hidden_version_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_build_script_of_a_patch_target_selects_every_package() {
    let mut extra = hidden("");
    extra.push(root_with(PATCH_HIDDEN));

    let (line, stderr) = filter_after_edit(&extra, "vendor/hidden/build.rs", "{}", "{ }");

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_member_below_a_patch_target_selects_every_package() {
    let mut extra = hidden("[dependencies]\nplain = { path = \"../../crates/plain\" }\n");
    extra.push(root_with(PATCH_HIDDEN));

    let (line, stderr) = filter_after_edit(
        &extra,
        "crates/plain/Cargo.toml",
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    );

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_path_dependency_of_a_patch_target_selects_every_package() {
    let mut extra = hidden("[dependencies]\ndeep = { path = \"../deep\" }\n");
    extra.push(("vendor/deep/Cargo.toml".to_string(), manifest("deep", "")));
    extra.push(("vendor/deep/src/lib.rs".to_string(), String::new()));
    extra.push(root_with(PATCH_HIDDEN));

    let (line, stderr) = filter_after_edit(
        &extra,
        "vendor/deep/Cargo.toml",
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    );

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_patch_target_of_the_cargo_config_selects_every_package() {
    let mut extra = hidden("");
    extra.push(config("config.toml", PATCH_HIDDEN));

    let (line, stderr) = hidden_version_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_patch_target_of_the_legacy_cargo_config_selects_every_package() {
    let mut extra = hidden("");
    extra.push(config("config", PATCH_HIDDEN));

    let (line, stderr) = hidden_version_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_changed_path_override_of_the_cargo_config_selects_every_package() {
    let mut extra = hidden("");
    extra.push(config("config.toml", "paths = [\"vendor/hidden\"]\n"));

    let (line, stderr) = hidden_version_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_cargo_config_with_an_include_selects_every_package() {
    let extra = [
        config("config.toml", "include = [\"other.toml\"]\n"),
        config("other.toml", ""),
    ];

    let (line, stderr) = description_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_cargo_config_that_cannot_be_parsed_selects_every_package() {
    let extra = [config("config.toml", "[patch\n")];

    let (line, stderr) = description_change(&extra);

    assert_every_package(&line, &stderr);
}

#[test]
fn a_patch_of_another_crate_keeps_the_selection_of_a_member_narrow() {
    let mut extra = hidden("");
    extra.push(root_with(PATCH_HIDDEN));
    extra.push(config("config.toml", "[build]\njobs = 1\n"));

    let (line, stderr) = description_change(&extra);

    assert_selected(&line, &stderr, "top");
    assert!(!line.contains("package(plain)"), "{line:?}\n{stderr}");
}

fn filter_of_a_change_behind_head(args: &[&str]) -> (String, String) {
    let files = fixture();
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    let manifest = "crates/corex/Cargo.toml";
    init_repository(root, &files);
    edit(
        root,
        &files,
        manifest,
        "description = \"alpha\"",
        "description = \"beta\"",
    );
    commit_all(root, "change");
    write(root, "README.md", "notes\n");
    commit_all(root, "notes");
    let output = run_filter_with(root, &[manifest], args);
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_committed_manifest_change_behind_head_selects_every_package() {
    let (line, stderr) = filter_of_a_change_behind_head(&[]);

    for name in ["corex", "mid", "plain"] {
        assert_selected(&line, &stderr, name);
    }
}

#[test]
fn a_given_base_is_read_for_the_listed_manifest() {
    let (line, stderr) = filter_of_a_change_behind_head(&["--base", "HEAD~2"]);

    assert_selected(&line, &stderr, "mid");
    assert!(!line.contains("package(plain)"), "{line}\n{stderr}");
}

fn included_config_change(include: &str, path: &str) -> (String, String) {
    let extra = [
        config("config.toml", &format!("include = [{include}]\n")),
        (path.to_string(), "[env]\nFLAG = \"a\"\n".to_string()),
    ];
    filter_after_edit(&extra, path, "\"a\"", "\"b\"")
}

#[test]
fn a_changed_file_that_the_cargo_config_includes_selects_every_package() {
    let (line, stderr) = included_config_change("\"extra.toml\"", ".cargo/extra.toml");

    assert_selected(&line, &stderr, "plain");
}

#[test]
fn a_changed_file_that_the_cargo_config_includes_from_outside_selects_every_package() {
    let (line, stderr) =
        included_config_change("{ path = \"../tools/flags.toml\" }", "tools/flags.toml");

    assert_selected(&line, &stderr, "plain");
}

fn nested_workspace() -> Vec<(String, String)> {
    let mut files = vec![
        (
            "rust/Cargo.toml".to_string(),
            "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"\n".to_string(),
        ),
        ("rust/a/build.rs".to_string(), COREX_BUILD.to_string()),
    ];
    for (name, dependencies) in [
        ("a", ""),
        ("b", "[dependencies]\na = { path = \"../a\" }\n"),
    ] {
        files.extend([
            (
                format!("rust/{name}/Cargo.toml"),
                manifest(name, dependencies),
            ),
            (
                format!("rust/{name}/src/lib.rs"),
                "pub fn f() {}\n".to_string(),
            ),
            (
                format!("rust/{name}/tests/{name}_it.rs"),
                test_of(name, "\"a\""),
            ),
        ]);
    }
    files
}

fn nested_build_script_change(files: &[(String, String)]) -> (String, String) {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    init_repository(root, files);
    edit(root, files, "rust/a/build.rs", "MODE=a", "MODE=b");
    let output = run_filter(root, &["rust/a/build.rs"]);
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_build_script_of_a_workspace_without_a_root_manifest_selects_its_dependents() {
    let (line, stderr) = nested_build_script_change(&nested_workspace());

    assert_selected(&line, &stderr, "b");
}

#[test]
fn a_build_script_of_an_excluded_workspace_selects_its_dependents() {
    let mut files = fixture();
    files.push((
        "Cargo.toml".to_string(),
        ROOT.replace(
            "resolver = \"2\"\n",
            "resolver = \"2\"\nexclude = [\"rust\"]\n",
        ),
    ));
    files.extend(nested_workspace());

    let (line, stderr) = nested_build_script_change(&files);

    assert_selected(&line, &stderr, "b");
}

#[test]
fn a_changed_description_selects_a_dependent_with_underscore_dependency_tables() {
    let mut extra = package(
        "legacydev",
        "[dev_dependencies]\ncorex = { path = \"../corex\" }\n",
        "pub fn nothing() {}\n",
        "corex::MODE",
    );
    extra.extend(package(
        "legacybuild",
        "[target.'cfg(unix)'.build_dependencies]\ncorex = { path = \"../corex\" }\n",
        "pub fn nothing() {}\n",
        "\"a\"",
    ));

    let (line, stderr) = description_change(&extra);

    assert_selected(&line, &stderr, "legacydev");
    assert_selected(&line, &stderr, "legacybuild");
}
