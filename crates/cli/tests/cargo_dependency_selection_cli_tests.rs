#[path = "support/cargo_deps_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;
use std::process::Command;

use fixture::{changed_paths, edit, remove, repository_from, test_file, Edit, PACKAGES};

struct Outcome {
    helper_selected: bool,
    packages: BTreeSet<&'static str>,
    reasons: Vec<String>,
}

fn run(edits: &[Edit]) -> Outcome {
    run_without(&[], edits)
}

fn run_without(omit: &[&str], edits: &[Edit]) -> Outcome {
    run_from(omit, &[], edits)
}

fn run_from(omit: &[&str], base_edits: &[Edit], edits: &[Edit]) -> Outcome {
    let repository = repository_from(None, omit, base_edits, edits);
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--task", "test", "--base", "HEAD"]);
    for path in changed_paths(edits) {
        command.args(["--changed", path]);
    }
    let output = command
        .current_dir(repository.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let files: BTreeSet<String> = json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect();
    let packages = PACKAGES
        .into_iter()
        .filter(|package| files.contains(&test_file(package)))
        .collect();
    let reasons = json["data"]["deopts"]
        .as_array()
        .map(|deopts| {
            deopts
                .iter()
                .filter(|deopt| deopt["scope"].as_str() == Some("workspace"))
                .map(|deopt| deopt["reason"].as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default();
    let helper_selected = files.contains("vendor/helper/tests/helper_it.rs");
    Outcome {
        helper_selected,
        packages,
        reasons,
    }
}

fn selects(edits: &[Edit], expected: &[&str]) {
    let outcome = run(edits);
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

fn selects_all(edits: &[Edit]) {
    let outcome = run(edits);
    let all: BTreeSet<&str> = PACKAGES.into_iter().collect();
    assert_eq!(outcome.packages, all, "reasons: {:?}", outcome.reasons);
    assert!(
        outcome.reasons.iter().all(|reason| !reason.is_empty()) && !outcome.reasons.is_empty(),
        "no reason in the output"
    );
}

const LOCK: &str = "Cargo.lock";
const ROOT: &str = "Cargo.toml";
const COREL: &str = "crates/corelib/Cargo.toml";
const APP: &str = "crates/app/Cargo.toml";
const OTHER: &str = "crates/other/Cargo.toml";

#[test]
fn rule1_a_version_of_a_transitive_entry_selects_its_members_and_their_dependents() {
    selects(
        &[edit(
            LOCK,
            "name = \"ext_t\"\nversion = \"1.0.0\"",
            "name = \"ext_t\"\nversion = \"1.0.1\"",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule1_a_checksum_of_an_entry_selects_the_members_that_reach_it_only() {
    selects(
        &[edit(LOCK, "checksum = \"dddd\"", "checksum = \"d2d2\"")],
        &["other"],
    );
}

#[test]
fn rule1_a_source_of_an_entry_selects_the_members_that_reach_it_only() {
    selects(
        &[edit(
            LOCK,
            "name = \"ext_a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aaaa\"",
            "name = \"ext_a\"\nversion = \"1.0.0\"\nsource = \"git+https://example.invalid/ext_a#abc\"",
        )],
        &["app"],
    );
}

#[test]
fn rule1_a_dependency_list_of_an_entry_selects_the_members_that_reach_it() {
    selects(
        &[edit(
            LOCK,
            "checksum = \"bbbb\"\ndependencies = [\n \"ext_t\",\n]",
            "checksum = \"bbbb\"\ndependencies = [\n \"ext_c\",\n \"ext_t\",\n]",
        )],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule1_a_removed_entry_selects_the_members_that_reached_it_in_the_base() {
    selects(
        &[
            edit(
                LOCK,
                "[[package]]\nname = \"ext_c\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"dddd\"\n\n",
                "",
            ),
            edit(
                LOCK,
                "dependencies = [\n \"ext_c\",\n \"helper\",\n]",
                "dependencies = [\n \"helper\",\n]",
            ),
        ],
        &["other"],
    );
}

#[test]
fn rule1_an_added_entry_selects_the_members_that_reach_it_in_the_head() {
    selects(
        &[
            edit(
                LOCK,
                "[[package]]\nname = \"ext_r\"",
                "[[package]]\nname = \"ext_new\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"hhhh\"\n\n[[package]]\nname = \"ext_r\"",
            ),
            edit(
                LOCK,
                "dependencies = [\n \"ext_c\",\n \"helper\",\n]",
                "dependencies = [\n \"ext_c\",\n \"ext_new\",\n \"helper\",\n]",
            ),
        ],
        &["other"],
    );
}

#[test]
fn rule1_a_version_line_of_a_path_package_outside_the_workspace_selects_its_dependents() {
    selects(
        &[edit(
            LOCK,
            "name = \"helper\"\nversion = \"1.0.0\"",
            "name = \"helper\"\nversion = \"1.0.1\"",
        )],
        &["other"],
    );
}

#[test]
fn rule1_control_a_version_line_of_a_member_in_the_lock_alone_selects_nothing() {
    selects(
        &[edit(
            LOCK,
            "name = \"corelib\"\nversion = \"0.1.0\"",
            "name = \"corelib\"\nversion = \"0.1.1\"",
        )],
        &[],
    );
}

#[test]
fn rule1_control_a_new_header_version_and_an_order_change_select_nothing() {
    selects(
        &[
            edit(LOCK, "version = 3\n", "version = 4\n"),
            edit(
                LOCK,
                "dependencies = [\n \"corelib\",\n \"ext_a\",\n \"ext_dev\",\n \"rootpkg\",\n]",
                "dependencies = [\n \"rootpkg\",\n \"ext_dev\",\n \"ext_a\",\n \"corelib\",\n]",
            ),
        ],
        &[],
    );
}

#[test]
fn rule1_a_lock_that_does_not_parse_selects_all_with_a_reason() {
    selects_all(&[edit(LOCK, "version = 3\n", "version = [3\n")]);
}

#[test]
fn rule1_a_lock_dependency_that_does_not_resolve_selects_all_with_a_reason() {
    selects_all(&[edit(
        LOCK,
        "dependencies = [\n \"ext_c\",\n \"helper\",\n]",
        "dependencies = [\n \"ext_c\",\n \"ghost\",\n \"helper\",\n]",
    )]);
}

#[test]
fn rule2_a_requirement_of_a_dependency_selects_the_members_that_reach_it() {
    selects(
        &[
            edit(COREL, "ext_b = \"1\"", "ext_b = \"2\""),
            edit(
                LOCK,
                "name = \"ext_b\"\nversion = \"1.0.0\"",
                "name = \"ext_b\"\nversion = \"2.0.0\"",
            ),
        ],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_a_feature_of_a_dependency_selects_the_members_that_reach_it_without_a_lock_change() {
    selects(
        &[edit(
            COREL,
            "ext_b = \"1\"",
            "ext_b = { version = \"1\", features = [\"x\"] }",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_a_feature_in_a_member_selects_the_other_members_that_unify_it() {
    selects(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "ext_c = { version = \"1\", optional = true, features = [\"x\"] }",
        )],
        &["other"],
    );
}

#[test]
fn rule2_default_features_of_a_dependency_select_its_members() {
    selects(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "ext_c = { version = \"1\", optional = true, default-features = false }",
        )],
        &["other"],
    );
}

#[test]
fn rule2_an_optional_flag_of_a_dependency_selects_its_members() {
    selects(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "ext_c = \"1\"",
        )],
        &["other"],
    );
}

#[test]
fn rule2_a_rename_of_a_dependency_selects_its_members() {
    selects(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "renamed = { version = \"1\", optional = true, package = \"ext_c\" }",
        )],
        &["other"],
    );
}

#[test]
fn rule2_a_git_source_of_a_dependency_selects_its_members() {
    selects(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "ext_c = { git = \"https://example.invalid/ext_c\", optional = true }",
        )],
        &["other"],
    );
}

#[test]
fn rule2_a_path_of_a_dependency_selects_its_members() {
    selects(
        &[edit(OTHER, "vendor/helper\"", "vendor/helper2\"")],
        &["other"],
    );
}

#[test]
fn rule2_a_dev_dependency_requirement_selects_the_declaring_member_only() {
    selects(
        &[
            edit(APP, "ext_dev = \"1\"", "ext_dev = \"2\""),
            edit(
                LOCK,
                "name = \"ext_dev\"\nversion = \"1.0.0\"",
                "name = \"ext_dev\"\nversion = \"2.0.0\"",
            ),
        ],
        &["app"],
    );
}

#[test]
fn rule2_a_build_dependency_requirement_selects_the_members_that_reach_it() {
    selects(
        &[
            edit(COREL, "ext_build = \"1\"", "ext_build = \"2\""),
            edit(
                LOCK,
                "name = \"ext_build\"\nversion = \"1.0.0\"",
                "name = \"ext_build\"\nversion = \"2.0.0\"",
            ),
        ],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_a_dependency_in_a_target_table_selects_the_members_that_reach_it() {
    selects(
        &[edit(
            COREL,
            "[features]",
            "[target.'cfg(unix)'.dependencies]\next_c = \"1\"\n\n[features]",
        )],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_a_removed_dependency_selects_the_declaring_member() {
    selects(
        &[edit(APP, "\n[dev-dependencies]\next_dev = \"1\"\n", "")],
        &["app"],
    );
}

#[test]
fn rule2_a_workspace_dependencies_entry_selects_the_members_that_reach_it() {
    selects(
        &[
            edit(ROOT, "ext_a = \"1.0\"", "ext_a = \"1.1\""),
            edit(
                LOCK,
                "name = \"ext_a\"\nversion = \"1.0.0\"",
                "name = \"ext_a\"\nversion = \"1.1.0\"",
            ),
        ],
        &["app"],
    );
}

#[test]
fn rule2_a_feature_table_entry_of_a_member_selects_the_member_and_its_dependents() {
    selects(
        &[edit(COREL, "fast = []", "fast = [\"ext_b/x\"]")],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_control_a_comment_and_a_key_order_change_select_nothing() {
    selects(
        &[edit(
            COREL,
            "[dependencies]\next_b = \"1\"\n\n[build-dependencies]\next_build = \"1\"",
            "# note\n[build-dependencies]\next_build = \"1\"\n\n[dependencies]\next_b = \"1\"",
        )],
        &[],
    );
}

#[test]
fn rule3_a_version_of_a_member_selects_the_member_and_its_dependents() {
    selects(
        &[
            edit(COREL, "version = \"0.1.0\"", "version = \"0.1.1\""),
            edit(
                LOCK,
                "name = \"corelib\"\nversion = \"0.1.0\"",
                "name = \"corelib\"\nversion = \"0.1.1\"",
            ),
        ],
        &["app", "corelib"],
    );
}

#[test]
fn rule3_a_version_of_the_root_package_selects_the_root_package_and_its_dependents() {
    selects(
        &[
            edit(
                ROOT,
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
            edit(
                LOCK,
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
        ],
        &["app", "rootpkg"],
    );
}

#[test]
fn rule3_a_workspace_version_selects_the_members_that_inherit_it() {
    selects(
        &[
            edit(
                ROOT,
                "[workspace.package]\nversion = \"0.1.0\"",
                "[workspace.package]\nversion = \"0.2.0\"",
            ),
            edit(
                LOCK,
                "name = \"other\"\nversion = \"0.1.0\"",
                "name = \"other\"\nversion = \"0.2.0\"",
            ),
        ],
        &["other"],
    );
}

#[test]
fn rule4_a_profile_change_selects_all_with_a_reason() {
    selects_all(&[edit(
        ROOT,
        "debug-assertions = true",
        "debug-assertions = false",
    )]);
}

#[test]
fn rule4_a_resolver_change_selects_all_with_a_reason() {
    selects_all(&[edit(ROOT, "resolver = \"2\"", "resolver = \"1\"")]);
}

#[test]
fn rule4_a_members_change_selects_all_with_a_reason() {
    selects_all(&[edit(
        ROOT,
        "members = [\"crates/app\", \"crates/corelib\", \"crates/other\"]",
        "members = [\"crates/app\", \"crates/other\", \"crates/corelib\"]",
    )]);
}

#[test]
fn rule4_an_exclude_change_selects_all_with_a_reason() {
    selects_all(&[edit(ROOT, "\"vendor/helper2\", ", "")]);
}

#[test]
fn rule4_a_toolchain_change_selects_all_with_a_reason() {
    selects_all(&[edit("rust-toolchain.toml", "1.80.0", "1.81.0")]);
}

#[test]
fn rule4_a_cargo_config_change_selects_all_with_a_reason() {
    selects_all(&[edit(".cargo/config.toml", "MODE = \"a\"", "MODE = \"b\"")]);
}

#[test]
fn rule4_a_rust_lint_of_the_workspace_selects_all_with_a_reason() {
    selects_all(&[edit(
        ROOT,
        "[workspace.lints.clippy]",
        "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n\n[workspace.lints.clippy]",
    )]);
}

#[test]
fn rule4_control_a_clippy_lint_of_the_workspace_selects_nothing() {
    selects(
        &[edit(ROOT, "dbg_macro = \"warn\"", "dbg_macro = \"deny\"")],
        &[],
    );
}

#[test]
fn rule4_a_patch_selects_the_members_that_reach_the_replaced_dependency() {
    selects(
        &[edit(
            ROOT,
            "[profile.dev]",
            "[patch.crates-io]\next_c = { path = \"vendor/ext_c_a\" }\n\n[profile.dev]",
        )],
        &["other"],
    );
}

#[test]
fn rule4_a_patch_of_a_dependency_that_no_graph_has_selects_all_with_a_reason() {
    selects_all(&[edit(
        ROOT,
        "[profile.dev]",
        "[patch.crates-io]\nghost = { path = \"vendor/ext_c_a\" }\n\n[profile.dev]",
    )]);
}

#[test]
fn rule4_a_manifest_that_does_not_parse_selects_all_with_a_reason() {
    selects_all(&[edit(COREL, "[features]", "[features")]);
}

#[test]
fn rule4_an_unknown_top_level_table_selects_all_with_a_reason() {
    selects_all(&[edit(
        COREL,
        "[features]",
        "[mystery]\nkey = 1\n\n[features]",
    )]);
}

#[test]
fn rule4_control_a_package_table_change_of_a_member_selects_the_member_and_its_dependents() {
    selects(
        &[edit(COREL, "edition = \"2021\"", "edition = \"2024\"")],
        &["app", "corelib"],
    );
}

fn selects_without_lock(edits: &[Edit], expected: &[&str]) {
    let outcome = run_without(&["Cargo.lock"], edits);
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule2_without_a_lock_a_requirement_selects_the_members_that_declare_it_or_depend_on_one() {
    selects_without_lock(
        &[edit(COREL, "ext_b = \"1\"", "ext_b = \"2\"")],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_without_a_lock_a_requirement_of_one_member_leaves_the_others_out() {
    selects_without_lock(
        &[edit(
            OTHER,
            "ext_c = { version = \"1\", optional = true }",
            "ext_c = { version = \"2\", optional = true }",
        )],
        &["other"],
    );
}

#[test]
fn rule3_without_a_lock_a_version_of_a_member_selects_the_member_and_its_dependents() {
    selects_without_lock(
        &[edit(COREL, "version = \"0.1.0\"", "version = \"0.1.1\"")],
        &["app", "corelib"],
    );
}

#[test]
fn rule4_a_dependency_that_the_lock_does_not_list_selects_all_with_a_reason() {
    selects_all(&[edit(
        COREL,
        "ext_b = \"1\"",
        "ext_b = \"1\"\nbrand_new = \"1\"",
    )]);
}

#[test]
fn rule4_an_edition_change_of_the_root_package_without_a_resolver_key_selects_all() {
    let outcome = run_from(
        &[],
        &[edit(ROOT, "resolver = \"2\"\n", "")],
        &[edit(ROOT, "edition = \"2021\"", "edition = \"2018\"")],
    );
    let all: BTreeSet<&str> = PACKAGES.into_iter().collect();
    assert_eq!(outcome.packages, all, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule4_control_an_edition_change_of_the_root_package_with_a_resolver_key_selects_the_package() {
    selects(
        &[edit(
            ROOT,
            "edition = \"2021\"\n\n[dependencies]",
            "edition = \"2018\"\n\n[dependencies]",
        )],
        &["app", "rootpkg"],
    );
}

#[test]
fn rule2_control_a_workspace_dependency_that_no_member_uses_selects_nothing() {
    selects(
        &[edit(
            ROOT,
            "ext_a = \"1.0\"",
            "ext_a = \"1.0\"\next_t = \"1\"\next_u = \"1\"",
        )],
        &[],
    );
}

#[test]
fn rule3_control_a_package_metadata_change_selects_nothing() {
    selects(
        &[edit(
            COREL,
            "[features]",
            "[package.metadata]\nkey = \"value\"\n\n[features]",
        )],
        &[],
    );
}

#[test]
fn rule3_a_root_package_version_leaves_out_a_package_below_the_root_that_is_not_a_member() {
    let outcome = run(&[
        edit(
            ROOT,
            "name = \"rootpkg\"\nversion = \"0.1.0\"",
            "name = \"rootpkg\"\nversion = \"0.1.1\"",
        ),
        edit(
            LOCK,
            "name = \"rootpkg\"\nversion = \"0.1.0\"",
            "name = \"rootpkg\"\nversion = \"0.1.1\"",
        ),
    ]);
    assert!(!outcome.helper_selected, "{:?}", outcome.reasons);
}

fn other_reaches_ext_t() -> [Edit; 2] {
    [
        edit(
            OTHER,
            "helper = { path = \"../../vendor/helper\" }",
            "helper = { path = \"../../vendor/helper\" }\next_t = \"1\"",
        ),
        edit(
            LOCK,
            "dependencies = [\n \"ext_c\",\n \"helper\",\n]",
            "dependencies = [\n \"ext_c\",\n \"ext_t\",\n \"helper\",\n]",
        ),
    ]
}

fn selects_with_other_reaching_ext_t(edits: &[Edit], expected: &[&str]) {
    selects_with_base(&other_reaches_ext_t(), edits, expected);
}

fn selects_with_base(base_edits: &[Edit], edits: &[Edit], expected: &[&str]) {
    let outcome = run_from(&[], base_edits, edits);
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule2_a_feature_of_a_dependency_selects_the_members_that_reach_what_it_forwards_to() {
    selects_with_other_reaching_ext_t(
        &[edit(
            COREL,
            "ext_b = \"1\"",
            "ext_b = { version = \"1\", features = [\"x\"] }",
        )],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_default_features_of_a_dependency_select_the_members_that_reach_what_it_forwards_to() {
    selects_with_other_reaching_ext_t(
        &[edit(
            COREL,
            "ext_b = \"1\"",
            "ext_b = { version = \"1\", default-features = false }",
        )],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_a_workspace_dependency_feature_selects_the_members_that_reach_what_it_forwards_to() {
    let [other_manifest, other_lock] = other_reaches_ext_t();
    selects_with_base(
        &[
            other_manifest,
            other_lock,
            edit(ROOT, "ext_a = \"1.0\"", "ext_a = \"1.0\"\next_b = \"1\""),
            edit(COREL, "ext_b = \"1\"", "ext_b = { workspace = true }"),
        ],
        &[edit(
            ROOT,
            "ext_b = \"1\"",
            "ext_b = { version = \"1\", features = [\"x\"] }",
        )],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_a_feature_entry_of_a_member_selects_the_members_that_reach_what_it_forwards_to() {
    selects_with_other_reaching_ext_t(
        &[edit(COREL, "fast = []", "fast = []\nx = [\"ext_b/x\"]")],
        &["app", "corelib", "other"],
    );
}

fn corelib_with_features(features: &'static str) -> Vec<Edit> {
    let [other_manifest, other_lock] = other_reaches_ext_t();
    vec![
        other_manifest,
        other_lock,
        edit(COREL, "fast = []", features),
    ]
}

#[test]
fn rule2_a_feature_that_enables_a_forwarding_feature_selects_the_members_that_reach_what_it_forwards_to(
) {
    selects_with_base(
        &corelib_with_features("fast = []\nx = [\"ext_b/x\"]"),
        &[edit(COREL, "fast = []", "fast = [\"x\"]")],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_a_chain_of_member_features_selects_the_members_that_reach_what_it_forwards_to() {
    selects_with_base(
        &corelib_with_features("fast = []\nx = [\"ext_b/x\"]\ny = [\"x\"]"),
        &[edit(COREL, "fast = []", "fast = [\"y\"]")],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_control_a_feature_that_enables_a_feature_without_a_dependency_does_not_select_the_members_that_reach_what_it_forwards_to(
) {
    selects_with_base(
        &corelib_with_features("fast = []\nx = []"),
        &[edit(COREL, "fast = []", "fast = [\"x\"]")],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_control_a_requirement_of_a_dependency_does_not_select_the_members_that_reach_what_it_forwards_to(
) {
    selects_with_other_reaching_ext_t(&[edit(COREL, "ext_b = \"1\"", "ext_b = \"1.0\"")], &[]);
}

fn other_uses_a_git_copy_of_ext_t() -> [Edit; 4] {
    [
        edit(
            OTHER,
            "helper = { path = \"../../vendor/helper\" }",
            "helper = { path = \"../../vendor/helper\" }\next_t = { git = \"https://example.invalid/ext_t\", rev = \"abc\" }",
        ),
        edit(
            LOCK,
            "dependencies = [\n \"ext_c\",\n \"helper\",\n]",
            "dependencies = [\n \"ext_c\",\n \"ext_t 1.0.0 (git+https://example.invalid/ext_t?rev=abc)\",\n \"helper\",\n]",
        ),
        edit(
            LOCK,
            "dependencies = [\n \"ext_t\",\n]",
            "dependencies = [\n \"ext_t 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)\",\n]",
        ),
        edit(
            LOCK,
            "[[package]]\nname = \"helper\"",
            "[[package]]\nname = \"ext_t\"\nversion = \"1.0.0\"\nsource = \"git+https://example.invalid/ext_t?rev=abc#0123456789abcdef\"\n\n[[package]]\nname = \"helper\"",
        ),
    ]
}

#[test]
fn rule1_a_registry_entry_next_to_a_git_entry_of_the_same_name_and_version_selects_its_members() {
    selects_with_base(
        &other_uses_a_git_copy_of_ext_t(),
        &[edit(LOCK, "checksum = \"gggg\"", "checksum = \"g2g2\"")],
        &["app", "corelib"],
    );
}

#[test]
fn rule1_a_git_entry_next_to_a_registry_entry_of_the_same_name_and_version_selects_its_members() {
    selects_with_base(
        &other_uses_a_git_copy_of_ext_t(),
        &[edit(LOCK, "#0123456789abcdef", "#fedcba9876543210")],
        &["other"],
    );
}

fn registry_copy_of_the_member_corelib() -> Vec<Edit> {
    vec![
        edit(
            LOCK,
            "dependencies = [\n \"corelib\",\n \"ext_a\",",
            "dependencies = [\n \"corelib 0.1.0\",\n \"ext_a\",",
        ),
        edit(
            LOCK,
            "name = \"ext_dev\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"eeee\"",
            "name = \"ext_dev\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"eeee\"\ndependencies = [\n \"corelib 0.1.0 (registry+https://github.com/rust-lang/crates.io-index)\",\n]",
        ),
        edit(
            LOCK,
            "[[package]]\nname = \"ext_a\"",
            "[[package]]\nname = \"corelib\"\nversion = \"0.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"hhhh\"\n\n[[package]]\nname = \"ext_a\"",
        ),
    ]
}

#[test]
fn rule1_a_member_dependency_without_a_source_next_to_a_registry_copy_of_the_same_version_resolves()
{
    selects_with_base(
        &registry_copy_of_the_member_corelib(),
        &[edit(
            LOCK,
            "name = \"ext_t\"\nversion = \"1.0.0\"",
            "name = \"ext_t\"\nversion = \"1.0.1\"",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule1_control_a_registry_copy_of_a_member_name_does_not_select_the_member() {
    selects_with_base(
        &registry_copy_of_the_member_corelib(),
        &[edit(LOCK, "checksum = \"hhhh\"", "checksum = \"h2h2\"")],
        &["app"],
    );
}

fn corelib_dev_depends_on_ext_c() -> [Edit; 2] {
    [
        edit(
            COREL,
            "[features]\nfast = []",
            "[dev-dependencies]\next_c = \"1\"\n\n[features]\nfast = []",
        ),
        edit(
            LOCK,
            "\"ext_b\",\n \"ext_build\",\n]",
            "\"ext_b\",\n \"ext_build\",\n \"ext_c\",\n]",
        ),
    ]
}

fn corelib_depends_on_ext_c() -> [Edit; 2] {
    [
        edit(
            COREL,
            "[features]\nfast = []",
            "[dependencies.ext_c]\nversion = \"1\"\n\n[features]\nfast = []",
        ),
        edit(
            LOCK,
            "\"ext_b\",\n \"ext_build\",\n]",
            "\"ext_b\",\n \"ext_build\",\n \"ext_c\",\n]",
        ),
    ]
}

#[test]
fn rule1_a_lock_entry_that_a_member_reaches_by_a_dev_dependency_leaves_out_the_dependents_of_the_member(
) {
    selects_with_base(
        &corelib_dev_depends_on_ext_c(),
        &[edit(LOCK, "checksum = \"dddd\"", "checksum = \"d2d2\"")],
        &["corelib", "other"],
    );
}

#[test]
fn rule1_control_a_lock_entry_that_a_member_reaches_by_a_normal_dependency_selects_its_dependents()
{
    selects_with_base(
        &corelib_depends_on_ext_c(),
        &[edit(LOCK, "checksum = \"dddd\"", "checksum = \"d2d2\"")],
        &["app", "corelib", "other"],
    );
}

#[test]
fn rule2_a_dev_dependency_of_a_member_selects_the_declaring_member_and_not_its_dependents() {
    selects_with_base(
        &corelib_dev_depends_on_ext_c(),
        &[edit(
            COREL,
            "ext_c = \"1\"",
            "ext_c = { version = \"1\", features = [\"x\"] }",
        )],
        &["corelib", "other"],
    );
}

#[test]
fn rule2_control_a_normal_dependency_of_a_member_selects_the_declaring_member_and_its_dependents() {
    selects_with_base(
        &corelib_depends_on_ext_c(),
        &[edit(
            COREL,
            "[dependencies.ext_c]\nversion = \"1\"",
            "[dependencies.ext_c]\nversion = \"1\"\nfeatures = [\"x\"]",
        )],
        &["app", "corelib", "other"],
    );
}

fn corelib_depends_on_ext_r() -> [Edit; 2] {
    [
        edit(
            COREL,
            "[features]\nfast = []",
            "[dependencies.ext_r]\nversion = \"1\"\n\n[features]\nfast = []",
        ),
        edit(
            LOCK,
            "\"ext_b\",\n \"ext_build\",\n]",
            "\"ext_b\",\n \"ext_build\",\n \"ext_r\",\n]",
        ),
    ]
}

#[test]
fn rule2_a_dependency_that_adds_no_feature_to_a_locked_entry_selects_the_other_members_of_the_entry(
) {
    selects(&corelib_depends_on_ext_r(), &["app", "corelib", "rootpkg"]);
}

#[test]
fn rule2_control_a_dependency_with_a_new_feature_selects_the_other_members_of_the_entry() {
    selects(
        &[
            edit(
                COREL,
                "[features]\nfast = []",
                "[dependencies.ext_r]\nversion = \"1\"\nfeatures = [\"x\"]\n\n[features]\nfast = []",
            ),
            edit(
                LOCK,
                "\"ext_b\",\n \"ext_build\",\n]",
                "\"ext_b\",\n \"ext_build\",\n \"ext_r\",\n]",
            ),
        ],
        &["app", "corelib", "rootpkg"],
    );
}

#[test]
fn rule2_a_requirement_of_a_locked_dependency_leaves_out_the_other_members_of_the_entry() {
    selects_with_base(
        &corelib_depends_on_ext_r(),
        &[edit(
            COREL,
            "[dependencies.ext_r]\nversion = \"1\"",
            "[dependencies.ext_r]\nversion = \"1.0\"",
        )],
        &[],
    );
}

#[test]
fn rule2_control_a_requirement_of_a_locked_dependency_with_a_new_resolution_selects_the_other_members_of_the_entry(
) {
    selects_with_base(
        &corelib_depends_on_ext_r(),
        &[
            edit(
                COREL,
                "[dependencies.ext_r]\nversion = \"1\"",
                "[dependencies.ext_r]\nversion = \"1.0\"",
            ),
            edit(LOCK, "checksum = \"ffff\"", "checksum = \"f2f2\""),
        ],
        &["app", "corelib", "rootpkg"],
    );
}

const HELPER: &str = "vendor/helper/Cargo.toml";

fn helper_is_a_nested_workspace() -> [Edit; 1] {
    [edit(
        HELPER,
        "edition = \"2021\"\n",
        "edition = \"2021\"\n\n[workspace]\n",
    )]
}

#[test]
fn rule4_a_profile_of_a_nested_workspace_selects_its_members_and_their_path_dependents() {
    let outcome = run_from(
        &[],
        &helper_is_a_nested_workspace(),
        &[edit(
            HELPER,
            "[workspace]\n",
            "[workspace]\n\n[profile.dev]\nopt-level = 1\n",
        )],
    );
    let expected: BTreeSet<&str> = ["other"].into_iter().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
    assert!(outcome.helper_selected, "{:?}", outcome.reasons);
}

#[test]
fn rule4_control_a_profile_of_the_root_workspace_still_selects_all() {
    selects_all(&[edit(
        ROOT,
        "debug-assertions = true",
        "debug-assertions = false",
    )]);
}

#[test]
fn rule4_an_added_member_selects_the_new_member_and_its_dependents() {
    let outcome = run(&[edit(
        ROOT,
        "members = [\"crates/app\", \"crates/corelib\", \"crates/other\"]",
        "members = [\"crates/app\", \"crates/corelib\", \"crates/other\", \"vendor/helper\"]",
    )]);
    let expected: BTreeSet<&str> = ["other"].into_iter().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
    assert!(outcome.helper_selected, "{:?}", outcome.reasons);
}

#[test]
fn rule4_control_a_member_pattern_selects_all_with_a_reason() {
    selects_all(&[edit(
        ROOT,
        "members = [\"crates/app\", \"crates/corelib\", \"crates/other\"]",
        "members = [\"crates/*\"]",
    )]);
}

fn corelib_removed() -> [Edit; 2] {
    [
        edit(
            ROOT,
            "members = [\"crates/app\", \"crates/corelib\", \"crates/other\"]",
            "members = [\"crates/app\", \"crates/other\"]",
        ),
        remove(COREL),
    ]
}

#[test]
fn rule4_a_removed_member_selects_the_members_that_reached_it_in_the_base() {
    selects(&corelib_removed(), &["app"]);
}

#[test]
fn rule4_control_a_removed_member_does_not_select_a_member_that_did_not_reach_it() {
    let outcome = run(&corelib_removed());
    assert!(!outcome.packages.contains("other"), "{:?}", outcome.reasons);
    assert!(
        !outcome.packages.contains("rootpkg"),
        "{:?}",
        outcome.reasons
    );
}

fn edition_moves_to_the_workspace_package() -> Edit {
    edit(
        ROOT,
        "edition = \"2021\"\n\n[dependencies]",
        "edition.workspace = true\n\n[dependencies]",
    )
}

#[test]
fn rule4_an_edition_that_moves_to_the_workspace_package_with_the_same_value_selects_nothing() {
    let outcome = run_from(
        &[],
        &[edit(ROOT, "resolver = \"2\"\n", "")],
        &[edition_moves_to_the_workspace_package()],
    );
    assert!(
        outcome.packages.is_empty(),
        "reasons: {:?}",
        outcome.reasons
    );
}

#[test]
fn rule4_control_an_edition_that_moves_to_a_workspace_package_with_another_value_selects_all() {
    let outcome = run_from(
        &[],
        &[edit(ROOT, "resolver = \"2\"\n", "")],
        &[
            edition_moves_to_the_workspace_package(),
            edit(
                ROOT,
                "edition = \"2021\"\n\n[workspace.dependencies]",
                "edition = \"2018\"\n\n[workspace.dependencies]",
            ),
        ],
    );
    let all: BTreeSet<&str> = PACKAGES.into_iter().collect();
    assert_eq!(outcome.packages, all, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule3_a_package_key_that_no_cargo_variable_exposes_selects_nothing() {
    selects(
        &[edit(
            COREL,
            "name = \"corelib\"\n",
            "name = \"corelib\"\nkeywords = [\"core\"]\ncategories = [\"development-tools\"]\ndocumentation = \"https://example.com\"\nexclude = [\"/docs\"]\n",
        )],
        &[],
    );
}

#[test]
fn rule3_control_a_package_key_that_a_cargo_variable_exposes_selects_the_member_and_its_dependents()
{
    for added in [
        "name = \"corelib\"\ndescription = \"core\"\n",
        "name = \"corelib\"\nhomepage = \"https://example.com\"\n",
        "name = \"corelib\"\nrepository = \"https://example.com/repo\"\n",
        "name = \"corelib\"\nlicense = \"MIT\"\n",
        "name = \"corelib\"\nlicense-file = \"LICENSE\"\n",
        "name = \"corelib\"\nreadme = \"README.md\"\n",
        "name = \"corelib\"\nauthors = [\"a\"]\n",
    ] {
        selects(
            &[edit(COREL, "name = \"corelib\"\n", added)],
            &["app", "corelib"],
        );
    }
}

#[test]
fn rule3_control_a_rust_version_of_a_member_selects_the_member_and_its_dependents() {
    selects(
        &[edit(
            COREL,
            "name = \"corelib\"\n",
            "name = \"corelib\"\nrust-version = \"1.70\"\n",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule3_a_documentation_key_of_a_library_target_selects_nothing() {
    selects(
        &[edit(
            COREL,
            "[dependencies]\next_b",
            "[lib]\ndoc-scrape-examples = false\n\n[dependencies]\next_b",
        )],
        &[],
    );
}

#[test]
fn rule3_control_a_doctest_key_of_a_library_target_selects_the_member_and_its_dependents() {
    selects(
        &[edit(
            COREL,
            "[dependencies]\next_b",
            "[lib]\ndoctest = false\n\n[dependencies]\next_b",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule3_a_workspace_package_key_that_no_cargo_variable_exposes_selects_nothing() {
    let outcome = run_from(
        &[],
        &[
            edit(
                ROOT,
                "[workspace.package]\n",
                "[workspace.package]\nkeywords = [\"a\"]\n",
            ),
            edit(
                COREL,
                "name = \"corelib\"\n",
                "name = \"corelib\"\nkeywords.workspace = true\n",
            ),
        ],
        &[edit(ROOT, "keywords = [\"a\"]", "keywords = [\"b\"]")],
    );
    assert!(
        outcome.packages.is_empty(),
        "reasons: {:?}",
        outcome.reasons
    );
}

#[test]
fn rule3_control_a_workspace_package_description_selects_the_members_that_inherit_it() {
    let outcome = run_from(
        &[],
        &[
            edit(
                ROOT,
                "[workspace.package]\n",
                "[workspace.package]\ndescription = \"a\"\n",
            ),
            edit(
                COREL,
                "name = \"corelib\"\n",
                "name = \"corelib\"\ndescription.workspace = true\n",
            ),
        ],
        &[edit(ROOT, "description = \"a\"", "description = \"b\"")],
    );
    let expected: BTreeSet<&str> = ["app", "corelib"].into_iter().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

const COREL_LIB: &str = "crates/corelib/src/lib.rs";
const COREL_TEST: &str = "crates/corelib/tests/corelib_it.rs";
const APP_LIB: &str = "crates/app/src/lib.rs";
const ROOT_LIB: &str = "src/lib.rs";
const OTHER_LIB: &str = "crates/other/src/lib.rs";
const VERSION_READER: &str = "pub const VERSION: &str = env!(\"CARGO_PKG_VERSION\");\n";

fn corelib_version_bump() -> Vec<Edit> {
    vec![
        edit(COREL, "version = \"0.1.0\"", "version = \"0.1.1\""),
        edit(
            LOCK,
            "name = \"corelib\"\nversion = \"0.1.0\"",
            "name = \"corelib\"\nversion = \"0.1.1\"",
        ),
    ]
}

fn selects_from(base_edits: &[Edit], edits: &[Edit], expected: &[&str]) {
    let outcome = run_from(&[], base_edits, edits);
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

fn without_reader(path: &'static str) -> Edit {
    edit(path, VERSION_READER, "")
}

fn corelib_reads(reader: &'static str) -> Vec<Edit> {
    vec![edit(COREL_LIB, VERSION_READER, reader)]
}

fn corelib_bump_selects_with_reader(reader: &'static str) {
    selects_from(
        &corelib_reads(reader),
        &corelib_version_bump(),
        &["app", "corelib"],
    );
}

#[test]
fn rule3_a_version_of_a_member_without_a_reader_selects_nothing() {
    selects_from(&[without_reader(COREL_LIB)], &corelib_version_bump(), &[]);
}

#[test]
fn rule3_a_version_of_the_root_package_without_a_reader_selects_nothing() {
    selects_from(
        &[without_reader(ROOT_LIB)],
        &[
            edit(
                ROOT,
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
            edit(
                LOCK,
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
        ],
        &[],
    );
}

#[test]
fn rule3_a_workspace_version_without_a_reader_selects_nothing() {
    selects_from(
        &[without_reader(OTHER_LIB)],
        &[
            edit(
                ROOT,
                "[workspace.package]\nversion = \"0.1.0\"",
                "[workspace.package]\nversion = \"0.2.0\"",
            ),
            edit(
                LOCK,
                "name = \"other\"\nversion = \"0.1.0\"",
                "name = \"other\"\nversion = \"0.2.0\"",
            ),
        ],
        &[],
    );
}

#[test]
fn rule3_a_requirement_version_of_a_path_dependency_without_a_reader_in_the_declaring_member_selects_nothing(
) {
    selects_from(
        &[without_reader(APP_LIB)],
        &[edit(
            APP,
            "corelib = { path = \"../corelib\" }",
            "corelib = { path = \"../corelib\", version = \"0.1\" }",
        )],
        &[],
    );
}

#[test]
fn rule3_control_a_requirement_version_of_a_path_dependency_with_a_reader_selects_the_declaring_member(
) {
    selects(
        &[edit(
            APP,
            "corelib = { path = \"../corelib\" }",
            "corelib = { path = \"../corelib\", version = \"0.1\" }",
        )],
        &["app"],
    );
}

#[test]
fn rule3_a_member_that_exposes_its_version_selects_its_dependents() {
    selects_from(
        &[without_reader(APP_LIB)],
        &corelib_version_bump(),
        &["app", "corelib"],
    );
}

#[test]
fn rule3_control_a_reader_in_a_dependent_does_not_select_it_for_the_version_of_a_member() {
    selects_from(&[without_reader(COREL_LIB)], &corelib_version_bump(), &[]);
}

#[test]
fn rule3_a_dependent_that_reads_cargo_metadata_is_selected_for_the_version_of_a_member() {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                APP_LIB,
                VERSION_READER,
                "pub fn metadata() {\n    std::process::Command::new(\"cargo\").arg(\"metadata\").output().unwrap();\n}\n",
            ),
        ],
        &corelib_version_bump(),
        &["app"],
    );
}

#[test]
fn rule3_a_dependent_that_runs_cargo_without_metadata_is_not_selected_for_the_version_of_a_member()
{
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                APP_LIB,
                VERSION_READER,
                "pub fn build() {\n    std::process::Command::new(\"cargo\").arg(\"build\").output().unwrap();\n}\n",
            ),
        ],
        &corelib_version_bump(),
        &[],
    );
}

#[test]
fn rule3_a_dependent_that_reads_the_lock_file_is_selected_for_the_version_of_a_member() {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                APP_LIB,
                VERSION_READER,
                "pub fn lock() -> String {\n    std::fs::read_to_string(\"../../Cargo.lock\").unwrap()\n}\n",
            ),
        ],
        &corelib_version_bump(),
        &["app"],
    );
}

#[test]
fn rule3_a_dependent_with_a_lock_file_name_as_data_is_not_selected_for_the_version_of_a_member() {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                APP_LIB,
                VERSION_READER,
                "pub const TYPES: &[(&str, &[&str])] = &[(\"toml\", &[\"*.toml\", \"Cargo.lock\"])];\n\npub fn skips(name: &str) -> bool {\n    name.ends_with(\"Cargo.lock\")\n}\n",
            ),
        ],
        &corelib_version_bump(),
        &[],
    );
}

#[test]
fn rule3_control_a_dependent_with_a_macro_that_includes_the_lock_file_is_selected_for_the_version_of_a_member(
) {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                APP_LIB,
                VERSION_READER,
                "macro_rules! lock {\n    ($p:literal) => {\n        include_str!($p)\n    };\n}\n\npub const LOCK: &str = lock!(\"../../Cargo.lock\");\n",
            ),
        ],
        &corelib_version_bump(),
        // The include names a macro parameter, so the closure cannot resolve it
        // and the selection stays the one of main.
        &["app", "corelib", "other", "rootpkg"],
    );
}

#[test]
fn rule3_reader_env_of_the_package_version() {
    corelib_bump_selects_with_reader(VERSION_READER);
}

#[test]
fn rule3_reader_option_env_of_a_version_part() {
    corelib_bump_selects_with_reader(
        "pub const MAJOR: Option<&str> = option_env!(\"CARGO_PKG_VERSION_MAJOR\");\n",
    );
}

#[test]
fn rule3_reader_env_with_a_name_that_is_built_at_compile_time() {
    corelib_bump_selects_with_reader(
        "pub const VERSION: &str = env!(concat!(\"CARGO_PKG_\", \"VERSION\"));\n",
    );
}

#[test]
fn rule3_reader_env_variable_at_run_time() {
    corelib_bump_selects_with_reader(
        "pub fn version() -> Option<String> {\n    std::env::var(\"CARGO_PKG_VERSION\").ok()\n}\n",
    );
}

#[test]
fn rule3_reader_include_of_cargo_toml() {
    corelib_bump_selects_with_reader(
        "pub const MANIFEST: &str = include_str!(\"../Cargo.toml\");\n",
    );
}

#[test]
fn rule3_reader_run_time_read_of_cargo_toml() {
    corelib_bump_selects_with_reader(
        "pub fn manifest() -> String {\n    std::fs::read_to_string(\"Cargo.toml\").unwrap()\n}\n",
    );
}

#[test]
fn rule3_reader_cargo_metadata() {
    corelib_bump_selects_with_reader(
        "pub fn metadata() {\n    std::process::Command::new(\"cargo\").arg(\"metadata\").output().unwrap();\n}\n",
    );
}

#[test]
fn rule3_reader_build_script() {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit("crates/corelib/build.rs", "", "fn main() {}\n"),
        ],
        &corelib_version_bump(),
        &["app", "corelib"],
    );
}

#[test]
fn rule3_reader_in_an_integration_test_file() {
    selects_from(
        &[
            without_reader(COREL_LIB),
            edit(
                COREL_TEST,
                "use corelib::run;\n",
                "use corelib::run;\n\nconst VERSION: &str = env!(\"CARGO_PKG_VERSION\");\n",
            ),
        ],
        &corelib_version_bump(),
        &["app", "corelib"],
    );
}

#[test]
fn rule3_reader_in_a_doc_comment() {
    corelib_bump_selects_with_reader(
        "/// ```\n/// assert_eq!(env!(\"CARGO_PKG_VERSION\"), \"0.1.0\");\n/// ```\npub fn documented() {}\n",
    );
}

#[test]
fn rule3_reader_include_of_a_file_of_another_member() {
    corelib_bump_selects_with_reader(
        "pub const OTHER: &str = include_str!(\"../../app/src/lib.rs\");\n",
    );
}

#[test]
fn rule3_reader_derive_of_an_external_crate() {
    corelib_bump_selects_with_reader("#[derive(external_derive::Thing)]\npub struct Marked;\n");
}

#[test]
fn rule3_reader_function_macro_of_an_external_crate() {
    corelib_bump_selects_with_reader("pub fn made() {\n    external_macro::make!();\n}\n");
}

#[test]
fn rule3_reader_attribute_of_an_external_crate() {
    corelib_bump_selects_with_reader("#[external_attr::mark]\npub fn marked() {}\n");
}

const LOG_DEPENDENCY: [(&str, &str, &str); 2] = [
    (COREL, "ext_b = \"1\"\n", "ext_b = \"1\"\nlog = \"0.4\"\n"),
    (
        LOCK,
        "dependencies = [\n \"ext_b\",\n \"ext_build\",\n]\n",
        "dependencies = [\n \"ext_b\",\n \"ext_build\",\n \"log\",\n]\n",
    ),
];

fn with_log_dependency(reader: &'static str) -> Vec<Edit> {
    let mut edits: Vec<Edit> = LOG_DEPENDENCY
        .iter()
        .map(|(path, from, to)| edit(path, from, to))
        .collect();
    edits.push(edit(
        LOCK,
        "[[package]]\nname = \"other\"",
        "[[package]]\nname = \"log\"\nversion = \"0.4.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"llll\"\n\n[[package]]\nname = \"other\"",
    ));
    edits.push(edit(COREL_LIB, VERSION_READER, reader));
    edits
}

#[test]
fn rule3_a_listed_macro_of_a_declared_dependency_is_no_reader() {
    selects_from(
        &with_log_dependency("pub fn trace() {\n    log::debug!(\"x\");\n}\n"),
        &corelib_version_bump(),
        &[],
    );
}

#[test]
fn rule3_control_a_listed_macro_name_without_the_dependency_is_a_reader() {
    corelib_bump_selects_with_reader("pub fn trace() {\n    log::debug!(\"x\");\n}\n");
}

#[test]
fn rule3_control_a_bare_macro_name_without_the_dependency_is_a_reader() {
    corelib_bump_selects_with_reader("pub fn trace() {\n    debug!(\"x\");\n}\n");
}

#[test]
fn rule3_a_macro_that_the_member_defines_is_no_reader() {
    selects_from(
        &corelib_reads(
            "macro_rules! local {\n    () => {\n        1\n    };\n}\n\npub fn made() -> u32 {\n    local!()\n}\n",
        ),
        &corelib_version_bump(),
        &[],
    );
}

#[test]
fn rule3_a_macro_that_the_member_defines_with_a_reader_is_a_reader() {
    corelib_bump_selects_with_reader(
        "macro_rules! local {\n    () => {\n        env!(\"CARGO_PKG_VERSION\")\n    };\n}\n\npub fn made() -> &'static str {\n    local!()\n}\n",
    );
}

const PATCH_TABLE: &str =
    "[patch.crates-io]\next_c = { path = \"vendor/ext_c_a\" }\n\n[profile.dev]";

#[test]
fn rule3_a_version_of_a_member_without_a_lock_and_with_a_patch_selects_the_member_and_its_dependents(
) {
    let outcome = run_from(
        &[LOCK],
        &[
            without_reader(COREL_LIB),
            edit(ROOT, "[profile.dev]", PATCH_TABLE),
        ],
        &[edit(COREL, "version = \"0.1.0\"", "version = \"0.1.1\"")],
    );
    let expected: BTreeSet<&str> = ["app", "corelib"].into_iter().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule3_control_a_version_of_a_member_without_a_lock_and_without_a_patch_selects_nothing() {
    let outcome = run_from(
        &[LOCK],
        &[without_reader(COREL_LIB)],
        &[edit(COREL, "version = \"0.1.0\"", "version = \"0.1.1\"")],
    );
    assert!(
        outcome.packages.is_empty(),
        "selected {:?}, reasons: {:?}",
        outcome.packages,
        outcome.reasons
    );
}

#[test]
fn rule2_a_requirement_change_with_an_identical_lock_closure_selects_nothing() {
    selects(&[edit(COREL, "ext_b = \"1\"", "ext_b = \"1.0\"")], &[]);
}

#[test]
fn rule2_a_workspace_requirement_change_with_an_identical_lock_closure_selects_nothing() {
    selects(&[edit(ROOT, "ext_a = \"1.0\"", "ext_a = \"1.0.0\"")], &[]);
}

#[test]
fn rule2_a_requirement_change_in_a_table_with_an_identical_lock_closure_selects_nothing() {
    selects(
        &[edit(
            COREL,
            "ext_build = \"1\"",
            "ext_build = { version = \"1.0\" }",
        )],
        &[],
    );
}

#[test]
fn rule2_control_a_requirement_change_without_a_lock_selects_the_declaring_member() {
    let outcome = run_without(&[LOCK], &[edit(COREL, "ext_b = \"1\"", "ext_b = \"1.0\"")]);
    let expected: BTreeSet<&str> = ["app", "corelib"].into_iter().collect();
    assert_eq!(outcome.packages, expected, "reasons: {:?}", outcome.reasons);
}

#[test]
fn rule2_control_a_requirement_change_with_a_new_locked_version_selects_the_members_that_reach_it()
{
    selects(
        &[
            edit(COREL, "ext_b = \"1\"", "ext_b = \"1.0.1\""),
            edit(
                LOCK,
                "name = \"ext_b\"\nversion = \"1.0.0\"",
                "name = \"ext_b\"\nversion = \"1.0.1\"",
            ),
        ],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_control_a_requirement_change_with_a_new_locked_version_below_the_dependency_selects_the_members_that_reach_it(
) {
    selects(
        &[
            edit(COREL, "ext_b = \"1\"", "ext_b = \"1.0\""),
            edit(
                LOCK,
                "name = \"ext_t\"\nversion = \"1.0.0\"",
                "name = \"ext_t\"\nversion = \"1.0.1\"",
            ),
        ],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_control_a_requirement_change_with_a_changed_feature_list_selects_the_members_that_reach_it(
) {
    selects(
        &[edit(
            COREL,
            "ext_b = \"1\"",
            "ext_b = { version = \"1.0\", features = [\"x\"] }",
        )],
        &["app", "corelib"],
    );
}

// Round 32, class 1: dependents that reach an override are not known. The nested
// workspace then keeps a wide selection and does not lose the path dependents of its members.
const REACHED_PATCH: &str =
    "[patch.crates-io]\nhelper = { path = \"vendor/helper\" }\n\n[profile.dev]";

#[test]
fn rule3_a_member_of_a_nested_workspace_keeps_its_dependents_when_the_root_is_unreadable() {
    let outcome = run_from(
        &[],
        &[
            helper_is_a_nested_workspace()
                .into_iter()
                .next()
                .expect("one edit"),
            edit(ROOT, "[profile.dev]", REACHED_PATCH),
            edit(
                "vendor/helper/src/lib.rs",
                "pub fn id()",
                "pub const V: &str = env!(\"CARGO_PKG_VERSION\");\npub fn id()",
            ),
        ],
        &[edit(HELPER, "version = \"1.0.0\"", "version = \"1.0.1\"")],
    );
    assert!(
        outcome.packages.contains("other"),
        "selected {:?}, reasons: {:?}",
        outcome.packages,
        outcome.reasons
    );
}

// Round 32, class 1: an ancestor manifest that does not parse may hold a workspace. The finding
// of a nested member then selects all.
#[test]
fn rule4_a_member_below_a_manifest_that_does_not_parse_selects_all() {
    let outcome = run_from(
        &[],
        &[edit("vendor/Cargo.toml", "", "[package")],
        &[edit(HELPER, "edition = \"2021\"", "edition = \"2024\"")],
    );
    let all: BTreeSet<&str> = PACKAGES.into_iter().collect();
    assert_eq!(outcome.packages, all, "reasons: {:?}", outcome.reasons);
}
