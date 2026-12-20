use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, DeoptScope, ManifestResolution};

const ENVIRONMENT: &str = "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {}\n    packageManagerDependencies:\n      pnpm:\n        specifier: 12.4.0\n        version: 12.4.0\n\npackages:\n\n  pnpm@12.4.0:\n    resolution: {integrity: sha512-pnpm==}\n    hasBin: true\n\nsnapshots:\n\n  pnpm@12.4.0: {}\n\n";

const WORKSPACE_PACKAGES: [&str; 3] = ["", "packages/a", "packages/b"];

fn entry(name: &str, specifier: &str, version: &str) -> String {
    format!("      {name}:\n        specifier: {specifier}\n        version: {version}\n")
}

fn importer(dir: &str, groups: &[(&str, String)]) -> String {
    if groups.is_empty() {
        return format!("  {dir}: {{}}\n\n");
    }
    let mut text = format!("  {dir}:\n");
    for (group, entries) in groups {
        text.push_str(&format!("    {group}:\n{entries}"));
    }
    text.push('\n');
    text
}

fn left_pad(specifier: &str, version: &str) -> Vec<(&'static str, String)> {
    vec![("dependencies", entry("left-pad", specifier, version))]
}

fn lockfile(importers: &[String], left_pad_version: &str) -> String {
    let importers = importers.concat();
    format!(
        "{ENVIRONMENT}---\nlockfileVersion: '9.0'\n\nimporters:\n\n{importers}packages:\n\n  left-pad@{left_pad_version}:\n    resolution: {{integrity: sha512-leftpad{left_pad_version}==}}\n\nsnapshots:\n\n  left-pad@{left_pad_version}: {{}}\n"
    )
}

fn read(lock_path: &str, lock_text: &str, package_dirs: &[&str], path: &Path) -> Option<String> {
    if path == Path::new(lock_path) {
        return Some(lock_text.to_string());
    }
    let dir = path.parent()?.to_str()?;
    (path.file_name()? == "package.json" && package_dirs.contains(&dir)).then(|| "{}".to_string())
}

fn resolve_with(
    lock_path: &str,
    base: &str,
    current: &str,
    package_dirs: &[&str],
) -> ManifestResolution {
    let changed = vec![PathBuf::from(lock_path)];
    resolve_manifest_changes(
        &changed,
        &|p: &Path| read(lock_path, base, package_dirs, p),
        &|p: &Path| read(lock_path, current, package_dirs, p),
    )
}

fn resolve(base: &str, current: &str) -> ManifestResolution {
    resolve_with("pnpm-lock.yaml", base, current, &WORKSPACE_PACKAGES)
}

fn importer_names(resolution: &ManifestResolution) -> Vec<(&str, Vec<&str>)> {
    resolution
        .importer_changes
        .iter()
        .map(|change| {
            (
                change.dir.as_str(),
                change.names.iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

fn package_names(resolution: &ManifestResolution) -> BTreeSet<&str> {
    resolution
        .changed_packages
        .iter()
        .map(String::as_str)
        .collect()
}

fn shared_left_pad() -> String {
    importer("packages/b", &left_pad("^1.3.0", "1.3.0"))
}

#[test]
fn importer_adding_a_resolved_dependency_is_scoped_to_that_importer() {
    let base = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let current = lockfile(
        &[
            importer("packages/a", &left_pad("^1.3.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    let resolution = resolve(&base, &current);
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importer_removing_a_dependency_is_scoped_to_that_importer() {
    let base = lockfile(
        &[
            importer("packages/a", &left_pad("^1.3.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    let current = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let resolution = resolve(&base, &current);
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importer_specifier_change_with_the_same_version_is_scoped_to_that_importer() {
    let base = lockfile(
        &[
            importer("packages/a", &left_pad("^1.0.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    let current = lockfile(
        &[
            importer("packages/a", &left_pad("~1.3.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    let resolution = resolve(&base, &current);
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importer_change_with_a_new_resolved_version_still_marks_the_package_changed() {
    let before = |version: &str| {
        lockfile(
            &[
                importer("packages/a", &left_pad("^1.3.0", version)),
                importer("packages/b", &left_pad("^1.3.0", version)),
            ],
            version,
        )
    };
    let resolution = resolve(&before("1.3.0"), &before("1.3.1"));
    assert_eq!(package_names(&resolution), BTreeSet::from(["left-pad"]));
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importers_that_change_together_give_one_entry_each_in_directory_order() {
    let base = lockfile(
        &[importer("packages/b", &[]), importer("packages/a", &[])],
        "1.3.0",
    );
    let current = lockfile(
        &[
            importer("packages/b", &left_pad("^1.3.0", "1.3.0")),
            importer("packages/a", &left_pad("^1.3.0", "1.3.0")),
        ],
        "1.3.0",
    );
    let resolution = resolve(&base, &current);
    assert_eq!(
        importer_names(&resolution),
        [
            ("packages/a", vec!["left-pad"]),
            ("packages/b", vec!["left-pad"])
        ]
    );
}

#[test]
fn root_importer_change_is_scoped_to_the_repository_root() {
    let base = lockfile(&[importer(".", &[])], "1.3.0");
    let current = lockfile(&[importer(".", &left_pad("^1.3.0", "1.3.0"))], "1.3.0");
    let resolution = resolve(&base, &current);
    assert_eq!(importer_names(&resolution), [("", vec!["left-pad"])]);
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importer_of_a_nested_lockfile_is_scoped_below_the_lockfile_directory() {
    let base = lockfile(&[importer("app", &[])], "1.3.0");
    let current = lockfile(&[importer("app", &left_pad("^1.3.0", "1.3.0"))], "1.3.0");
    let resolution = resolve_with("tools/pnpm-lock.yaml", &base, &current, &["tools/app"]);
    assert_eq!(
        importer_names(&resolution),
        [("tools/app", vec!["left-pad"])]
    );
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn importer_without_a_workspace_package_deopts_to_its_directory_and_names_it() {
    let base = lockfile(&[shared_left_pad()], "1.3.0");
    let current = lockfile(
        &[
            importer("packages/ghost", &left_pad("^1.3.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(
        deopt.scope,
        DeoptScope::Package("packages/ghost".to_string())
    );
    assert_eq!(deopt.path, "pnpm-lock.yaml");
    assert!(deopt.reason.contains("packages/ghost"), "{}", deopt.reason);
    assert!(!deopt.precise);
    assert!(resolution.importer_changes.is_empty());
}

#[test]
fn importer_workspace_link_change_deopts_to_its_directory_and_names_the_link() {
    let base = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let link = vec![("dependencies", entry("demo-b", "workspace:*", "link:../b"))];
    let current = lockfile(&[importer("packages/a", &link), shared_left_pad()], "1.3.0");
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(deopt.reason.contains("packages/a"), "{}", deopt.reason);
    assert!(deopt.reason.contains("demo-b"), "{}", deopt.reason);
    assert!(resolution.importer_changes.is_empty());
}

#[test]
fn importer_registry_style_spec_linked_to_a_workspace_package_deopts_to_its_directory() {
    let base = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let link = vec![("dependencies", entry("demo-b", "^1.0.0", "link:../b"))];
    let current = lockfile(&[importer("packages/a", &link), shared_left_pad()], "1.3.0");
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(deopt.reason.contains("demo-b"), "{}", deopt.reason);
    assert!(resolution.importer_changes.is_empty());
}

#[test]
fn importer_outside_the_lockfile_directory_deopts_to_the_lockfile_directory() {
    let base = lockfile(&[importer("../shared", &[])], "1.3.0");
    let current = lockfile(
        &[importer("../shared", &left_pad("^1.3.0", "1.3.0"))],
        "1.3.0",
    );
    let resolution = resolve_with("tools/pnpm-lock.yaml", &base, &current, &["shared"]);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Package("tools".to_string()));
    assert!(deopt.reason.contains("../shared"), "{}", deopt.reason);
    assert!(resolution.importer_changes.is_empty());
}

#[test]
fn importer_change_outside_the_dependency_groups_deopts_to_its_directory_and_names_it() {
    let with_meta = |injected: &str| {
        format!(
            "  packages/a:\n    dependencies:\n{}    dependenciesMeta:\n      left-pad:\n        injected: {injected}\n\n",
            entry("left-pad", "^1.3.0", "1.3.0")
        )
    };
    let base = lockfile(&[with_meta("false"), shared_left_pad()], "1.3.0");
    let current = lockfile(&[with_meta("true"), shared_left_pad()], "1.3.0");
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(deopt.reason.contains("packages/a"), "{}", deopt.reason);
    assert!(
        deopt.reason.contains("dependenciesMeta"),
        "{}",
        deopt.reason
    );
    assert!(resolution.importer_changes.is_empty());
}

#[test]
fn environment_change_keeps_its_workspace_deopt_next_to_an_importer_change() {
    let base = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let current = lockfile(
        &[
            importer("packages/a", &left_pad("^1.3.0", "1.3.0")),
            shared_left_pad(),
        ],
        "1.3.0",
    )
    .replace("12.4.0", "12.5.0");
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
    assert!(resolution.deopts[0].reason.contains("package manager"));
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
}

#[test]
fn lockfile_change_without_an_importer_or_package_change_keeps_the_workspace_deopt() {
    let base = lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0");
    let current = format!("{base}\n");
    let resolution = resolve(&base, &current);
    assert!(resolution.importer_changes.is_empty());
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
    assert_eq!(
        resolution.deopts[0].reason,
        "lockfile changed but no package-level diff detected"
    );
}

#[test]
fn importer_change_next_to_an_overrides_change_keeps_the_workspace_deopt() {
    let with_overrides = |text: String, pinned: &str| {
        text.replace(
            "\npackages:\n\n  left-pad@",
            &format!("\noverrides:\n  left-pad: {pinned}\n\npackages:\n\n  left-pad@"),
        )
    };
    let base = with_overrides(
        lockfile(&[importer("packages/a", &[]), shared_left_pad()], "1.3.0"),
        "1.3.0",
    );
    let current = with_overrides(
        lockfile(
            &[
                importer("packages/a", &left_pad("^1.3.0", "1.3.0")),
                shared_left_pad(),
            ],
            "1.3.0",
        ),
        "1.2.0",
    );
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
    assert_eq!(
        resolution.deopts[0].reason,
        "lockfile changed but no package-level diff detected"
    );
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
}

fn projects_lockfile(projects: &[(&str, &[(&str, &str)])]) -> String {
    let mut text = String::from("---\nlockfileVersion: '13.0'\n\nprojects:\n");
    for (dir, dependencies) in projects {
        text.push_str(&format!("  {dir}:\n"));
        if !dependencies.is_empty() {
            text.push_str("    dependencies:\n");
        }
        for (name, specifier) in *dependencies {
            text.push_str(&format!("      {name}: {specifier}\n"));
        }
    }
    text.push_str("\npackages:\n  left-pad@1.3.0:\n    integrity: sha512-leftpad1.3.0==\n");
    text
}

#[test]
fn projects_section_adding_a_dependency_is_scoped_to_that_project() {
    let base = projects_lockfile(&[
        ("packages/a", &[]),
        ("packages/b", &[("left-pad", "^1.3.0")]),
    ]);
    let current = projects_lockfile(&[
        ("packages/a", &[("left-pad", "^1.3.0")]),
        ("packages/b", &[("left-pad", "^1.3.0")]),
    ]);
    let resolution = resolve(&base, &current);
    assert_eq!(
        importer_names(&resolution),
        [("packages/a", vec!["left-pad"])]
    );
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
}

#[test]
fn projects_section_workspace_link_change_deopts_to_its_directory_and_names_the_link() {
    let base = projects_lockfile(&[("packages/a", &[]), ("packages/b", &[])]);
    let current = projects_lockfile(&[
        ("packages/a", &[("demo-b", "workspace:*")]),
        ("packages/b", &[]),
    ]);
    let resolution = resolve(&base, &current);
    assert_eq!(resolution.deopts.len(), 1, "{:?}", resolution.deopts);
    let deopt = &resolution.deopts[0];
    assert_eq!(deopt.scope, DeoptScope::Package("packages/a".to_string()));
    assert!(deopt.reason.contains("demo-b"), "{}", deopt.reason);
    assert!(resolution.importer_changes.is_empty());
}
