use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, Deopt, DeoptScope, ManifestResolution};

const FAILED_TO_PARSE: &str = "failed to parse package.json";

fn resolve(path: &str, base: Option<&str>, current: Option<&str>) -> ManifestResolution {
    let changed = vec![PathBuf::from(path)];
    let base = base.map(str::to_string);
    let current = current.map(str::to_string);
    resolve_manifest_changes(&changed, &|_: &Path| base.clone(), &|_: &Path| {
        current.clone()
    })
}

fn names(resolution: &ManifestResolution) -> BTreeSet<&str> {
    resolution
        .changed_packages
        .iter()
        .map(String::as_str)
        .collect()
}

fn only_deopt(resolution: &ManifestResolution) -> &Deopt {
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    &resolution.deopts[0]
}

fn with_field(field: &str, value: &str) -> String {
    if field == "name" {
        return format!("{{\"name\":{value}}}");
    }
    format!("{{\"name\":\"demo\",\"{field}\":{value}}}")
}

const RESOLUTION_FIELDS: [&str; 16] = [
    "name",
    "exports",
    "main",
    "module",
    "types",
    "typings",
    "imports",
    "type",
    "browser",
    "bin",
    "workspaces",
    "packageManager",
    "pnpm",
    "overrides",
    "resolutions",
    "sideEffects",
];

const INERT_FIELDS: [&str; 11] = [
    "version",
    "description",
    "keywords",
    "license",
    "author",
    "contributors",
    "repository",
    "homepage",
    "bugs",
    "funding",
    "private",
];

const DEPENDENCY_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

fn assert_field_deopt(field: &str, base: &str, current: &str) {
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, format!("package.json field {field} changed"));
    assert_eq!(deopt.path, "packages/a/package.json");
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(resolution.changed_packages.is_empty());
    let root = resolve("package.json", Some(base), Some(current));
    assert_eq!(only_deopt(&root).scope, DeoptScope::Workspace, "{field}");
}

#[test]
fn package_json_scripts_change_deopts_the_package_and_names_the_field() {
    let base = r#"{"name":"demo","scripts":{"test":"vitest"}}"#;
    let current = r#"{"name":"demo","scripts":{"test":"vitest run","lint":"eslint ."}}"#;
    assert_field_deopt("scripts", base, current);
}

#[test]
fn package_json_jest_config_change_deopts_and_names_the_field() {
    let base = r#"{"name":"demo","jest":{"testEnvironment":"node"}}"#;
    let current = r#"{"name":"demo","jest":{"testEnvironment":"jsdom"}}"#;
    assert_field_deopt("jest", base, current);
}

#[test]
fn package_json_engines_change_deopts_and_names_the_field() {
    let base = r#"{"name":"demo","engines":{"node":">=18"}}"#;
    let current = r#"{"name":"demo","engines":{"node":">=20"}}"#;
    assert_field_deopt("engines", base, current);
}

#[test]
fn package_json_dependencies_meta_change_deopts_and_names_the_field() {
    let base = r#"{"name":"demo","dependenciesMeta":{"sharp":{"built":false}}}"#;
    let current = r#"{"name":"demo","dependenciesMeta":{"sharp":{"built":true}}}"#;
    assert_field_deopt("dependenciesMeta", base, current);
}

#[test]
fn package_json_version_change_selects_nothing_and_records_no_deopt() {
    let base = r#"{"name":"demo","version":"1.0.0"}"#;
    let current = r#"{"name":"demo","version":"1.0.1"}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_inert_fields_select_nothing_and_record_no_deopt() {
    for field in INERT_FIELDS {
        let base = with_field(field, "\"one\"");
        let current = with_field(field, "\"two\"");
        let resolution = resolve("package.json", Some(&base), Some(&current));
        assert!(resolution.changed_packages.is_empty(), "{field}");
        assert!(
            resolution.deopts.is_empty(),
            "{field}: {:?}",
            resolution.deopts
        );
    }
}

#[test]
fn package_json_unknown_field_change_deopts_and_names_the_field() {
    let base = with_field("x-custom-tool", "{\"level\":1}");
    let current = with_field("x-custom-tool", "{\"level\":2}");
    assert_field_deopt("x-custom-tool", &base, &current);
}

#[test]
fn package_json_added_inert_field_selects_nothing_and_records_no_deopt() {
    let base = r#"{"name":"demo"}"#;
    let current = r#"{"name":"demo","license":"MIT"}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_dependency_version_change_selects_that_dependency() {
    let base = r#"{"name":"demo","dependencies":{"lodash":"4.17.20","react":"18.3.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"lodash":"4.17.21","react":"18.3.0"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_added_dependency_selects_that_dependency() {
    let base = r#"{"name":"demo","dependencies":{"react":"18.3.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"react":"18.3.0","lodash":"4.17.21"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_removed_dependency_selects_that_dependency() {
    let base = r#"{"name":"demo","dependencies":{"react":"18.3.0","lodash":"4.17.21"}}"#;
    let current = r#"{"name":"demo","dependencies":{"react":"18.3.0"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_dependency_section_added_selects_its_entries() {
    let base = r#"{"name":"demo"}"#;
    let current = r#"{"name":"demo","dependencies":{"lodash":"4.17.21","react":"18.3.0"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash", "react"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_dependency_section_removed_selects_its_entries() {
    let base = r#"{"name":"demo","devDependencies":{"vitest":"1.0.0"}}"#;
    let current = r#"{"name":"demo"}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["vitest"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_every_dependency_section_selects_its_changed_entry() {
    for field in DEPENDENCY_FIELDS {
        let base = with_field(field, "{\"left-pad\":\"1.0.0\",\"same\":\"1.0.0\"}");
        let current = with_field(field, "{\"left-pad\":\"1.1.0\",\"same\":\"1.0.0\"}");
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_eq!(names(&resolution), BTreeSet::from(["left-pad"]), "{field}");
        assert!(
            resolution.deopts.is_empty(),
            "{field}: {:?}",
            resolution.deopts
        );
    }
}

#[test]
fn package_json_dependency_reorder_selects_nothing() {
    let base = r#"{"name":"demo","dependencies":{"a":"1.0.0","b":"1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"1.0.0","a":"1.0.0"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_dependency_and_inert_changes_together_select_only_the_dependency() {
    let base = r#"{"name":"demo","version":"1.0.0","dependencies":{"lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","version":"1.1.0","dependencies":{"lodash":"4.17.21"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

const LINK_PREFIXES: [&str; 4] = ["workspace:", "link:", "file:", "portal:"];

fn workspace_link_reason(name: &str) -> String {
    format!("package.json dependency {name} is a workspace link")
}

fn assert_link_deopt(resolution: &ManifestResolution, name: &str, scope: DeoptScope) {
    let deopt = only_deopt(resolution);
    assert_eq!(deopt.reason, workspace_link_reason(name));
    assert_eq!(deopt.scope, scope);
    assert!(!deopt.precise);
    assert!(resolution.changed_packages.is_empty());
}

fn package_scope() -> DeoptScope {
    DeoptScope::Package("packages/a".to_string())
}

#[test]
fn package_json_workspace_spec_edit_deopts_the_package() {
    let base = r#"{"name":"demo","dependencies":{"@demo/b":"workspace:^1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"@demo/b":"workspace:*"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_link_deopt(&resolution, "@demo/b", package_scope());
}

#[test]
fn package_json_link_spec_edit_deopts_the_package() {
    let base = r#"{"name":"demo","dependencies":{"b":"link:../b"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"link:../c"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_link_deopt(&resolution, "b", package_scope());
}

#[test]
fn package_json_file_spec_edit_deopts_the_package() {
    let base = r#"{"name":"demo","dependencies":{"b":"file:../b"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"file:../c"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_link_deopt(&resolution, "b", package_scope());
}

#[test]
fn package_json_portal_spec_edit_deopts_the_package() {
    let base = r#"{"name":"demo","dependencies":{"b":"portal:../b"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"portal:../c"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_link_deopt(&resolution, "b", package_scope());
}

fn link_dependency(field: &str, prefix: &str) -> String {
    with_field(field, &format!("{{\"b\":\"{prefix}../b\"}}"))
}

#[test]
fn package_json_added_link_dependency_deopts_the_package() {
    for prefix in LINK_PREFIXES {
        let base = with_field("dependencies", "{}");
        let current = link_dependency("dependencies", prefix);
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_link_deopt(&resolution, "b", package_scope());
    }
}

#[test]
fn package_json_removed_link_dependency_deopts_the_package() {
    for prefix in LINK_PREFIXES {
        let base = link_dependency("devDependencies", prefix);
        let current = with_field("devDependencies", "{}");
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_link_deopt(&resolution, "b", package_scope());
    }
}

#[test]
fn package_json_registry_to_link_switch_deopts_the_package() {
    for prefix in LINK_PREFIXES {
        let base = with_field("dependencies", "{\"b\":\"1.0.0\"}");
        let current = link_dependency("dependencies", prefix);
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_link_deopt(&resolution, "b", package_scope());
    }
}

#[test]
fn package_json_link_to_registry_switch_deopts_the_package() {
    for prefix in LINK_PREFIXES {
        let base = link_dependency("dependencies", prefix);
        let current = with_field("dependencies", "{\"b\":\"1.0.0\"}");
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_link_deopt(&resolution, "b", package_scope());
    }
}

#[test]
fn package_json_root_link_dependency_edit_deopts_the_workspace() {
    let base = r#"{"name":"demo","dependencies":{"b":"workspace:^1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"workspace:*"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_link_deopt(&resolution, "b", DeoptScope::Workspace);
    assert_eq!(resolution.deopts[0].path, "package.json");
}

#[test]
fn package_json_every_dependency_section_deopts_a_link_edit() {
    for field in DEPENDENCY_FIELDS {
        let base = with_field(field, "{\"b\":\"workspace:^1.0.0\"}");
        let current = with_field(field, "{\"b\":\"workspace:*\"}");
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_link_deopt(&resolution, "b", package_scope());
    }
}

#[test]
fn package_json_link_and_registry_edits_together_select_only_the_registry_name() {
    let base = r#"{"name":"demo","dependencies":{"b":"workspace:^1.0.0","lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"workspace:*","lodash":"4.17.21"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, workspace_link_reason("b"));
}

#[test]
fn package_json_registry_version_edit_records_no_deopt_and_adds_the_name() {
    let base = r#"{"name":"demo","dependencies":{"b":"1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"1.1.0"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["b"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_unchanged_link_dependency_records_nothing() {
    let base = r#"{"name":"demo","version":"1.0.0","dependencies":{"b":"workspace:*"}}"#;
    let current = r#"{"name":"demo","version":"1.0.1","dependencies":{"b":"workspace:*"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn package_json_exports_change_keeps_the_package_deopt_and_names_the_field() {
    let base = r#"{"name":"demo","exports":{".":"./src/index.ts"}}"#;
    let current = r#"{"name":"demo","exports":{".":"./src/main.ts"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "package.json field exports changed");
    assert_eq!(deopt.path, "packages/a/package.json");
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(!deopt.precise);
    assert!(resolution.changed_packages.is_empty());
}

#[test]
fn package_json_side_effects_change_deopts_and_names_the_field() {
    let base = r#"{"name":"demo","sideEffects":false}"#;
    let current = r#"{"name":"demo","sideEffects":["./src/polyfill.ts"]}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "package.json field sideEffects changed");
    assert_eq!(deopt.path, "packages/a/package.json");
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(resolution.changed_packages.is_empty());
}

#[test]
fn package_json_exports_condition_reorder_keeps_the_deopt() {
    let base = r#"{"name":"demo","exports":{"import":"./a.mjs","require":"./a.cjs"}}"#;
    let current = r#"{"name":"demo","exports":{"require":"./a.cjs","import":"./a.mjs"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(
        only_deopt(&resolution).reason,
        "package.json field exports changed"
    );
}

#[test]
fn package_json_every_resolution_field_keeps_the_deopt_and_names_the_field() {
    for field in RESOLUTION_FIELDS {
        let base = with_field(field, "\"one\"");
        let current = with_field(field, "\"two\"");
        let package = resolve("packages/a/package.json", Some(&base), Some(&current));
        let deopt = only_deopt(&package);
        assert_eq!(deopt.reason, format!("package.json field {field} changed"));
        assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
        let root = resolve("package.json", Some(&base), Some(&current));
        assert_eq!(only_deopt(&root).scope, DeoptScope::Workspace, "{field}");
        assert!(package.changed_packages.is_empty(), "{field}");
    }
}

#[test]
fn package_json_added_resolution_field_keeps_the_deopt() {
    let base = r#"{"name":"demo"}"#;
    let current = r#"{"name":"demo","main":"./index.js"}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "package.json field main changed");
    assert_eq!(deopt.scope, DeoptScope::Workspace);
}

#[test]
fn package_json_removed_resolution_field_keeps_the_deopt() {
    let base = r#"{"name":"demo","types":"./index.d.ts"}"#;
    let current = r#"{"name":"demo"}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(
        only_deopt(&resolution).reason,
        "package.json field types changed"
    );
}

#[test]
fn package_json_two_resolution_fields_record_one_deopt_per_field() {
    let base = r#"{"name":"demo","main":"a.js","module":"a.mjs"}"#;
    let current = r#"{"name":"demo","main":"b.js","module":"b.mjs"}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    let reasons: BTreeSet<&str> = resolution
        .deopts
        .iter()
        .map(|d| d.reason.as_str())
        .collect();
    assert_eq!(
        reasons,
        BTreeSet::from([
            "package.json field main changed",
            "package.json field module changed"
        ])
    );
}

#[test]
fn package_json_resolution_field_and_dependency_change_do_both() {
    let base = r#"{"name":"demo","main":"a.js","dependencies":{"lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","main":"b.js","dependencies":{"lodash":"4.17.21"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert_eq!(
        only_deopt(&resolution).reason,
        "package.json field main changed"
    );
}

#[test]
fn package_json_invalid_json_at_base_keeps_the_deopt() {
    let resolution = resolve(
        "packages/a/package.json",
        Some("{ not json"),
        Some(r#"{"name":"demo"}"#),
    );
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, FAILED_TO_PARSE);
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
}

#[test]
fn package_json_invalid_json_at_current_keeps_the_deopt() {
    let resolution = resolve(
        "package.json",
        Some(r#"{"name":"demo"}"#),
        Some("{\"name\":"),
    );
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, FAILED_TO_PARSE);
    assert_eq!(deopt.scope, DeoptScope::Workspace);
}

#[test]
fn package_json_with_a_non_object_root_keeps_the_deopt() {
    let resolution = resolve("package.json", Some("[]"), Some(r#"{"name":"demo"}"#));
    assert_eq!(only_deopt(&resolution).reason, FAILED_TO_PARSE);
}

#[test]
fn package_json_with_a_non_object_dependency_section_keeps_the_deopt() {
    let base = r#"{"name":"demo","dependencies":{"lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","dependencies":"lodash"}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(only_deopt(&resolution).reason, FAILED_TO_PARSE);
}

#[test]
fn package_json_added_file_keeps_the_deopt() {
    let resolution = resolve("packages/a/package.json", None, Some(r#"{"name":"demo"}"#));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(!deopt.precise);
}

#[test]
fn package_json_deleted_file_keeps_the_deopt() {
    let resolution = resolve("package.json", Some(r#"{"name":"demo"}"#), None);
    assert_eq!(only_deopt(&resolution).scope, DeoptScope::Workspace);
}

#[test]
fn package_json_deopts_always_name_a_field_or_a_parse_failure() {
    let mut cases: Vec<(String, String)> = Vec::new();
    let fields = RESOLUTION_FIELDS
        .iter()
        .chain(INERT_FIELDS.iter())
        .chain(DEPENDENCY_FIELDS.iter())
        .chain(["unknown-field"].iter());
    for field in fields {
        cases.push((
            with_field(field, "{\"k\":\"one\"}"),
            with_field(field, "{\"k\":\"two\"}"),
        ));
        cases.push((with_field(field, "\"one\""), with_field(field, "\"two\"")));
    }
    cases.push(("{".to_string(), "{}".to_string()));
    for (base, current) in &cases {
        let resolution = resolve("packages/a/package.json", Some(base), Some(current));
        for deopt in &resolution.deopts {
            let names_a_field = deopt.reason.starts_with("package.json field ")
                && deopt.reason.ends_with(" changed");
            assert!(
                names_a_field || deopt.reason == FAILED_TO_PARSE,
                "{base} -> {current}: {}",
                deopt.reason
            );
        }
    }
}

fn lockfile(lodash: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  lodash@{lodash}:\n    resolution: {{integrity: sha512-v{lodash}==}}\n"
    )
}

#[test]
fn lockfile_bump_still_selects_the_bumped_package() {
    let resolution = resolve(
        "pnpm-lock.yaml",
        Some(&lockfile("4.17.20")),
        Some(&lockfile("4.17.21")),
    );
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty());
}

#[test]
fn lockfile_without_base_still_deopts_to_the_workspace() {
    let resolution = resolve("pnpm-lock.yaml", None, Some(&lockfile("4.17.21")));
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "no base pre-image available");
    assert_eq!(deopt.scope, DeoptScope::Workspace);
}

#[test]
fn unparsable_lockfile_still_deopts_with_its_own_reason() {
    let resolution = resolve(
        "pnpm-lock.yaml",
        Some("{ not yaml"),
        Some(&lockfile("4.17.21")),
    );
    assert_eq!(only_deopt(&resolution).reason, "failed to parse lockfile");
}

#[test]
fn cargo_lock_still_deopts_as_unsupported() {
    let resolution = resolve("crates/x/Cargo.lock", Some("a"), Some("b"));
    let deopt = only_deopt(&resolution);
    assert_eq!(
        deopt.reason,
        "precise diffing not supported for this manifest kind"
    );
    assert_eq!(deopt.scope, DeoptScope::Package("crates/x".to_string()));
}

#[test]
fn bazel_build_file_still_deopts_to_its_bazel_package() {
    let resolution = resolve("pkg/BUILD.bazel", None, None);
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "bazel BUILD file changed");
    assert_eq!(deopt.scope, DeoptScope::BazelPackage("pkg".to_string()));
}

#[test]
fn bazel_workspace_file_still_deopts_to_the_workspace() {
    let resolution = resolve("MODULE.bazel", None, None);
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "bazel workspace configuration changed");
    assert_eq!(deopt.scope, DeoptScope::Workspace);
}

#[test]
fn package_json_and_lockfile_changes_in_one_call_combine() {
    let contents: HashMap<&str, (String, String)> = HashMap::from([
        ("pnpm-lock.yaml", (lockfile("4.17.20"), lockfile("4.17.21"))),
        (
            "packages/a/package.json",
            (
                r#"{"dependencies":{"react":"18.3.0"}}"#.to_string(),
                r#"{"dependencies":{"react":"18.3.1"}}"#.to_string(),
            ),
        ),
    ]);
    let changed = vec![
        PathBuf::from("pnpm-lock.yaml"),
        PathBuf::from("packages/a/package.json"),
    ];
    let key = |path: &Path| path.to_str().unwrap().to_string();
    let resolution = resolve_manifest_changes(
        &changed,
        &|path: &Path| contents.get(key(path).as_str()).map(|pair| pair.0.clone()),
        &|path: &Path| contents.get(key(path).as_str()).map(|pair| pair.1.clone()),
    );
    assert_eq!(names(&resolution), BTreeSet::from(["lodash", "react"]));
    assert!(resolution.deopts.is_empty());
}
