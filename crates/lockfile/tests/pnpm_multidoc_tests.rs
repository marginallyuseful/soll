use std::path::{Path, PathBuf};

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::manifest::{resolve_manifest_changes, DeoptScope};
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;

fn environment_document(pnpm_version: &str) -> String {
    format!(
        "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {{}}\n    packageManagerDependencies:\n      '@pnpm/exe':\n        specifier: {pnpm_version}\n        version: {pnpm_version}\n      pnpm:\n        specifier: {pnpm_version}\n        version: {pnpm_version}\n\npackages:\n\n  '@pnpm/exe@{pnpm_version}':\n    resolution: {{integrity: sha512-exe{pnpm_version}==}}\n    hasBin: true\n\n  pnpm@{pnpm_version}:\n    resolution: {{integrity: sha512-pnpm{pnpm_version}==}}\n    hasBin: true\n\nsnapshots:\n\n  '@pnpm/exe@{pnpm_version}': {{}}\n\n  pnpm@{pnpm_version}: {{}}\n\n"
    )
}

fn project_document(lodash: &str, js_tokens: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\nsettings:\n  autoInstallPeers: true\n\nimporters:\n\n  .:\n    dependencies:\n      lodash:\n        specifier: ^4.17.0\n        version: {lodash}\n      react:\n        specifier: ^18.3.0\n        version: 18.3.0\n\npackages:\n\n  lodash@{lodash}:\n    resolution: {{integrity: sha512-lodash{lodash}==}}\n\n  react@18.3.0:\n    resolution: {{integrity: sha512-react==}}\n\n  loose-envify@1.4.0:\n    resolution: {{integrity: sha512-loose==}}\n\n  js-tokens@{js_tokens}:\n    resolution: {{integrity: sha512-tokens{js_tokens}==}}\n\nsnapshots:\n\n  lodash@{lodash}: {{}}\n\n  react@18.3.0:\n    dependencies:\n      loose-envify: 1.4.0\n\n  loose-envify@1.4.0:\n    dependencies:\n      js-tokens: {js_tokens}\n\n  js-tokens@{js_tokens}: {{}}\n"
    )
}

fn two_documents(pnpm_version: &str, lodash: &str, js_tokens: &str) -> String {
    let environment = environment_document(pnpm_version);
    let project = project_document(lodash, js_tokens);
    format!("{environment}---\n{project}")
}

fn changed_names(old: &str, new: &str) -> Vec<String> {
    let parser = PnpmLockfileParser;
    let old_hashes = compute_composite_hashes(&parser.parse(old).expect("old must parse"));
    let new_hashes = compute_composite_hashes(&parser.parse(new).expect("new must parse"));
    let mut names: Vec<String> = diff_lockfiles(&old_hashes, &new_hashes)
        .into_iter()
        .collect();
    names.sort();
    names
}

#[test]
fn pnpm_multidoc_parses_and_keeps_the_project_packages() {
    let content = two_documents("12.4.0", "4.17.21", "4.0.0");
    let result = PnpmLockfileParser
        .parse(&content)
        .expect("two documents must parse");
    let mut names: Vec<&str> = result.packages.keys().map(String::as_str).collect();
    names.sort();
    assert_eq!(names, ["js-tokens", "lodash", "loose-envify", "react"]);
    assert_eq!(result.packages["lodash"].version, "4.17.21");
}

#[test]
fn pnpm_multidoc_leaves_the_package_manager_packages_out() {
    let content = two_documents("12.4.0", "4.17.21", "4.0.0");
    let result = PnpmLockfileParser.parse(&content).unwrap();
    assert!(!result.packages.contains_key("pnpm"));
    assert!(!result.packages.contains_key("@pnpm/exe"));
}

#[test]
fn pnpm_multidoc_project_version_change_marks_only_that_package() {
    let old = two_documents("12.4.0", "4.17.20", "4.0.0");
    let new = two_documents("12.4.0", "4.17.21", "4.0.0");
    assert_eq!(changed_names(&old, &new), ["lodash"]);
}

#[test]
fn pnpm_multidoc_transitive_change_marks_the_dependents() {
    let old = two_documents("12.4.0", "4.17.21", "4.0.0");
    let new = two_documents("12.4.0", "4.17.21", "4.0.1");
    assert_eq!(
        changed_names(&old, &new),
        ["js-tokens", "loose-envify", "react"]
    );
}

#[test]
fn pnpm_multidoc_package_manager_change_is_a_workspace_deopt_with_a_clear_reason() {
    let old = two_documents("12.4.0", "4.17.21", "4.0.0");
    let new = two_documents("12.5.0", "4.17.21", "4.0.0");
    let changed = vec![PathBuf::from("pnpm-lock.yaml")];
    let resolution =
        resolve_manifest_changes(&changed, &|_: &Path| Some(old.clone()), &|_: &Path| {
            Some(new.clone())
        });
    assert!(resolution.changed_packages.is_empty());
    assert_eq!(resolution.deopts.len(), 1);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Workspace);
    assert!(
        deopt.reason.contains("package manager"),
        "reason was: {}",
        deopt.reason
    );
}

#[test]
fn pnpm_multidoc_package_manager_change_of_a_nested_lockfile_deopts_to_its_directory() {
    let old = two_documents("12.4.0", "4.17.21", "4.0.0");
    let new = two_documents("12.5.0", "4.17.21", "4.0.0");
    let changed = vec![PathBuf::from("tools/pnpm-lock.yaml")];
    let resolution =
        resolve_manifest_changes(&changed, &|_: &Path| Some(old.clone()), &|_: &Path| {
            Some(new.clone())
        });
    assert_eq!(resolution.deopts.len(), 1);
    assert_eq!(
        resolution.deopts[0].scope,
        DeoptScope::Package("tools".to_string())
    );
    assert!(resolution.deopts[0].reason.contains("package manager"));
}

#[test]
fn pnpm_multidoc_project_change_alone_does_not_deopt() {
    let old = two_documents("12.4.0", "4.17.20", "4.0.0");
    let new = two_documents("12.4.0", "4.17.21", "4.0.0");
    let changed = vec![PathBuf::from("pnpm-lock.yaml")];
    let resolution =
        resolve_manifest_changes(&changed, &|_: &Path| Some(old.clone()), &|_: &Path| {
            Some(new.clone())
        });
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
    assert!(resolution.changed_packages.contains("lodash"));
    assert_eq!(resolution.changed_packages.len(), 1);
}

#[test]
fn pnpm_multidoc_unchanged_content_neither_deopts_nor_changes_packages() {
    let content = two_documents("12.4.0", "4.17.21", "4.0.0");
    let changed = vec![PathBuf::from("pnpm-lock.yaml")];
    let resolution =
        resolve_manifest_changes(&changed, &|_: &Path| Some(content.clone()), &|_: &Path| {
            Some(content.clone())
        });
    assert!(resolution.deopts.is_empty());
    assert!(resolution.changed_packages.is_empty());
}

#[test]
fn pnpm_single_document_v9_reads_dependencies_from_snapshots() {
    let old = project_document("4.17.21", "4.0.0");
    let new = project_document("4.17.21", "4.0.1");
    assert_eq!(
        changed_names(&old, &new),
        ["js-tokens", "loose-envify", "react"]
    );
}

#[test]
fn pnpm_single_document_v9_resolved_deps_come_from_snapshots() {
    let result = PnpmLockfileParser
        .parse(&project_document("4.17.21", "4.0.0"))
        .unwrap();
    assert_eq!(
        result.packages["react"].resolved_deps.get("loose-envify"),
        Some(&"1.4.0".to_string())
    );
    assert_eq!(
        result.packages["loose-envify"]
            .resolved_deps
            .get("js-tokens"),
        Some(&"4.0.0".to_string())
    );
}
