mod common;

use common::*;

#[test]
fn types_package_selects_every_file_of_the_importer() {
    for name in ["@types/node", "@types/babel__core", "@types/react-dom"] {
        assert!(selects_all(name, None), "{name}");
    }
}

#[test]
fn types_package_in_the_root_importer_selects_every_file_of_the_root() {
    let files = added_dependency(".", "@types/node", &[]);
    let resolution = resolve("pnpm-lock.yaml", &files);
    let found = change(&resolution);
    assert_eq!(found.dir, "");
    assert!(found.all_files);
}

#[test]
fn ordinary_package_without_a_tsconfig_selects_by_name_only() {
    assert!(!selects_all("left-pad", None));
}

#[test]
fn name_that_resembles_types_but_is_not_in_the_types_scope_selects_by_name_only() {
    assert!(!selects_all("types-node", None));
    assert!(!selects_all("@typesafe/config", None));
}

#[test]
fn types_package_added_to_package_json_selects_every_file_of_the_package() {
    let files = package_json_files(
        r#"{"name":"a"}"#,
        r#"{"name":"a","devDependencies":{"@types/node":"^20.0.0"}}"#,
        None,
    );
    let resolution = resolve("packages/a/package.json", &files);
    let found = change(&resolution);
    assert_eq!(found.dir, "packages/a");
    assert!(found.all_files);
    assert!(resolution.changed_packages.contains("@types/node"));
}

#[test]
fn ordinary_package_json_edit_adds_no_importer_change() {
    let tsconfig = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let files = package_json_files(
        r#"{"name":"a","dependencies":{"lodash":"4.17.20"}}"#,
        r#"{"name":"a","dependencies":{"lodash":"4.17.21"}}"#,
        Some(tsconfig),
    );
    let resolution = resolve("packages/a/package.json", &files);
    assert!(resolution.importer_changes.is_empty());
    assert!(resolution.changed_packages.contains("lodash"));
}
