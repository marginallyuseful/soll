use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, Deopt, DeoptScope, ManifestResolution};

const FAILED_TO_PARSE: &str = "failed to parse package.json";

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

const TRACKED_FIELDS: [&str; 16] = [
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

const DEPENDENCY_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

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

fn package_scope() -> DeoptScope {
    DeoptScope::Package("packages/a".to_string())
}

#[test]
fn version_change_selects_nothing_and_records_no_deopt() {
    let base = r#"{"name":"demo","version":"1.0.0"}"#;
    let current = r#"{"name":"demo","version":"1.0.1"}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn every_inert_field_change_selects_nothing_and_records_no_deopt() {
    for field in INERT_FIELDS {
        let base = with_field(field, "\"one\"");
        let current = with_field(field, "\"two\"");
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert!(resolution.changed_packages.is_empty(), "{field}");
        assert!(
            resolution.deopts.is_empty(),
            "{field}: {:?}",
            resolution.deopts
        );
    }
}

#[test]
fn added_inert_field_selects_nothing_and_records_no_deopt() {
    let resolution = resolve(
        "package.json",
        Some(r#"{"name":"demo"}"#),
        Some(r#"{"name":"demo","license":"MIT"}"#),
    );
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn identical_package_json_selects_nothing_and_records_no_deopt() {
    let text = r#"{"name":"demo","scripts":{"test":"vitest"}}"#;
    let resolution = resolve("packages/a/package.json", Some(text), Some(text));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn dependency_version_change_selects_that_dependency() {
    let base = r#"{"name":"demo","dependencies":{"lodash":"4.17.20","react":"18.3.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"lodash":"4.17.21","react":"18.3.0"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn added_and_removed_dependencies_select_their_names() {
    let base = r#"{"name":"demo","dependencies":{"react":"18.3.0","left-pad":"1.3.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"react":"18.3.0","lodash":"4.17.21"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["left-pad", "lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn dependency_section_added_or_removed_selects_its_entries() {
    let bare = r#"{"name":"demo"}"#;
    let section = r#"{"name":"demo","devDependencies":{"vitest":"1.0.0","tsx":"4.0.0"}}"#;
    for (base, current) in [(bare, section), (section, bare)] {
        let resolution = resolve("package.json", Some(base), Some(current));
        assert_eq!(names(&resolution), BTreeSet::from(["tsx", "vitest"]));
        assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
    }
}

#[test]
fn every_dependency_section_selects_its_changed_entry() {
    for field in DEPENDENCY_FIELDS {
        let base = with_field(field, r#"{"left-pad":"1.0.0"}"#);
        let current = with_field(field, r#"{"left-pad":"1.1.0"}"#);
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_eq!(names(&resolution), BTreeSet::from(["left-pad"]), "{field}");
        assert!(resolution.deopts.is_empty(), "{field}");
    }
}

#[test]
fn dependency_reorder_selects_nothing() {
    let base = r#"{"name":"demo","dependencies":{"a":"1.0.0","b":"1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"1.0.0","a":"1.0.0"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn dependency_and_inert_changes_together_select_only_the_dependency() {
    let base = r#"{"name":"demo","version":"1.0.0","dependencies":{"lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","version":"1.1.0","dependencies":{"lodash":"4.17.21"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn every_field_outside_the_inert_list_deopts_and_names_the_field() {
    let fields = TRACKED_FIELDS
        .iter()
        .chain(["scripts", "jest", "engines", "unknown"].iter());
    for field in fields {
        let base = with_field(field, "\"one\"");
        let current = with_field(field, "\"two\"");
        let package = resolve("packages/a/package.json", Some(&base), Some(&current));
        let deopt = only_deopt(&package);
        assert_eq!(deopt.reason, format!("package.json field {field} changed"));
        assert_eq!(deopt.path, "packages/a/package.json");
        assert_eq!(deopt.scope, package_scope());
        assert!(!deopt.precise);
        let root = resolve("package.json", Some(&base), Some(&current));
        assert_eq!(only_deopt(&root).scope, DeoptScope::Workspace, "{field}");
    }
}

#[test]
fn added_or_removed_field_outside_the_inert_list_deopts() {
    let bare = r#"{"name":"demo"}"#;
    let with_main = r#"{"name":"demo","main":"./index.js"}"#;
    for (base, current) in [(bare, with_main), (with_main, bare)] {
        let resolution = resolve("packages/a/package.json", Some(base), Some(current));
        assert_eq!(
            only_deopt(&resolution).reason,
            "package.json field main changed"
        );
    }
}

#[test]
fn key_order_change_inside_exports_deopts() {
    let base = r#"{"name":"demo","exports":{"import":"./a.mjs","require":"./a.cjs"}}"#;
    let current = r#"{"name":"demo","exports":{"require":"./a.cjs","import":"./a.mjs"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(
        only_deopt(&resolution).reason,
        "package.json field exports changed"
    );
}

#[test]
fn two_changed_fields_record_one_deopt_per_field() {
    let base = r#"{"name":"demo","main":"a.js","module":"a.mjs"}"#;
    let current = r#"{"name":"demo","main":"b.js","module":"b.mjs"}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    let reasons: Vec<&str> = resolution
        .deopts
        .iter()
        .map(|d| d.reason.as_str())
        .collect();
    assert_eq!(
        reasons,
        [
            "package.json field main changed",
            "package.json field module changed"
        ]
    );
}

#[test]
fn field_and_dependency_change_do_both() {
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
fn name_change_selects_the_old_and_the_new_name_and_deopts() {
    let base = r#"{"name":"@demo/a","version":"1.0.0"}"#;
    let current = r#"{"name":"@demo/renamed","version":"1.0.0"}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(
        names(&resolution),
        BTreeSet::from(["@demo/a", "@demo/renamed"])
    );
    let deopt = only_deopt(&resolution);
    assert_eq!(deopt.reason, "package.json field name changed");
    assert_eq!(deopt.scope, package_scope());
}

#[test]
fn added_name_selects_the_new_name() {
    let resolution = resolve(
        "packages/a/package.json",
        Some("{}"),
        Some(r#"{"name":"@demo/a"}"#),
    );
    assert_eq!(names(&resolution), BTreeSet::from(["@demo/a"]));
}

fn link_deopt_reason(name: &str) -> String {
    format!("package.json dependency {name} is a workspace link")
}

#[test]
fn link_spec_edit_deopts_the_package_for_every_link_protocol() {
    for prefix in ["workspace:", "link:", "file:", "portal:"] {
        let base = format!(r#"{{"name":"demo","dependencies":{{"b":"{prefix}../b"}}}}"#);
        let current = format!(r#"{{"name":"demo","dependencies":{{"b":"{prefix}../c"}}}}"#);
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        let deopt = only_deopt(&resolution);
        assert_eq!(deopt.reason, link_deopt_reason("b"), "{prefix}");
        assert_eq!(deopt.scope, package_scope(), "{prefix}");
        assert!(resolution.changed_packages.is_empty(), "{prefix}");
    }
}

#[test]
fn link_dependency_added_removed_or_switched_deopts() {
    let none = r#"{"name":"demo"}"#;
    let link = r#"{"name":"demo","dependencies":{"b":"workspace:*"}}"#;
    let registry = r#"{"name":"demo","dependencies":{"b":"1.0.0"}}"#;
    for (base, current) in [
        (none, link),
        (link, none),
        (registry, link),
        (link, registry),
    ] {
        let resolution = resolve("packages/a/package.json", Some(base), Some(current));
        assert_eq!(only_deopt(&resolution).reason, link_deopt_reason("b"));
    }
}

#[test]
fn link_dependency_edit_in_every_section_deopts() {
    for field in DEPENDENCY_FIELDS {
        let base = with_field(field, r#"{"b":"workspace:^1.0.0"}"#);
        let current = with_field(field, r#"{"b":"workspace:*"}"#);
        let resolution = resolve("packages/a/package.json", Some(&base), Some(&current));
        assert_eq!(
            only_deopt(&resolution).reason,
            link_deopt_reason("b"),
            "{field}"
        );
    }
}

#[test]
fn root_link_dependency_edit_deopts_the_workspace() {
    let base = r#"{"name":"demo","dependencies":{"b":"workspace:^1.0.0"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"workspace:*"}}"#;
    let resolution = resolve("package.json", Some(base), Some(current));
    assert_eq!(only_deopt(&resolution).scope, DeoptScope::Workspace);
}

#[test]
fn link_and_registry_edits_together_select_only_the_registry_name() {
    let base = r#"{"name":"demo","dependencies":{"b":"workspace:^1.0.0","lodash":"4.17.20"}}"#;
    let current = r#"{"name":"demo","dependencies":{"b":"workspace:*","lodash":"4.17.21"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash"]));
    assert_eq!(only_deopt(&resolution).reason, link_deopt_reason("b"));
}

#[test]
fn unchanged_link_dependency_next_to_an_inert_edit_records_nothing() {
    let base = r#"{"name":"demo","version":"1.0.0","dependencies":{"b":"workspace:*"}}"#;
    let current = r#"{"name":"demo","version":"1.0.1","dependencies":{"b":"workspace:*"}}"#;
    let resolution = resolve("packages/a/package.json", Some(base), Some(current));
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn invalid_json_deopts_with_a_parse_reason() {
    let valid = r#"{"name":"demo"}"#;
    let cases = [
        (Some("{ not json"), Some(valid)),
        (Some(valid), Some("{\"name\":")),
        (Some("[]"), Some(valid)),
        (
            Some(r#"{"dependencies":{"lodash":"4.17.20"}}"#),
            Some(r#"{"dependencies":"lodash"}"#),
        ),
    ];
    for (base, current) in cases {
        let resolution = resolve("packages/a/package.json", base, current);
        let deopt = only_deopt(&resolution);
        assert_eq!(deopt.reason, FAILED_TO_PARSE, "{base:?} {current:?}");
        assert_eq!(deopt.scope, package_scope());
    }
}

#[test]
fn added_or_deleted_package_json_deopts() {
    let valid = Some(r#"{"name":"demo"}"#);
    let added = resolve("packages/a/package.json", None, valid);
    assert_eq!(only_deopt(&added).scope, package_scope());
    let deleted = resolve("package.json", valid, None);
    assert_eq!(only_deopt(&deleted).scope, DeoptScope::Workspace);
}

fn lockfile(lodash: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  lodash@{lodash}:\n    resolution: {{integrity: sha512-v{lodash}==}}\n"
    )
}

#[test]
fn package_json_and_lockfile_changes_in_one_call_combine() {
    let changed = vec![
        PathBuf::from("pnpm-lock.yaml"),
        PathBuf::from("packages/a/package.json"),
    ];
    let pick = |path: &Path, side: usize| -> Option<String> {
        match path.to_str()? {
            "pnpm-lock.yaml" => Some(lockfile(["4.17.20", "4.17.21"][side])),
            "packages/a/package.json" => Some(
                [
                    r#"{"dependencies":{"react":"18.3.0"}}"#,
                    r#"{"dependencies":{"react":"18.3.1"}}"#,
                ][side]
                    .to_string(),
            ),
            _ => None,
        }
    };
    let resolution =
        resolve_manifest_changes(&changed, &|p: &Path| pick(p, 0), &|p: &Path| pick(p, 1));
    assert_eq!(names(&resolution), BTreeSet::from(["lodash", "react"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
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
