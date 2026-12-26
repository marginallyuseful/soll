use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::vfs::MemoryFs;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::Interner;
use soll_resolver::import_trace::UnresolvedReason;
use soll_resolver::types::{Resolve, ResolvedModule};
use soll_resolver::typescript::{resolve_workspace_import, TypeScriptResolver, WorkspaceImport};

const FROM_FILE: &str = "project/apps/web/src/main.ts";

fn resolve(
    package_json: &str,
    files: &[&str],
    specifier: &str,
) -> Result<PathBuf, soll_core::Diagnostic> {
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/kit/package.json", package_json);
    for file in files {
        fs.add_file(&format!("project/{file}"), "");
    }
    let topology = WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![WorkspacePackage {
            name: "@acme/kit".to_string(),
            path: PathBuf::from("project/packages/kit"),
            main_entry: None,
            source_entry: None,
        }],
    );
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();
    match resolver.resolve(specifier, Path::new(FROM_FILE), &mut interner, &fs)? {
        ResolvedModule::Source { path, .. } => Ok(path),
        ResolvedModule::External { package_name } => panic!("external: {package_name}"),
    }
}

#[test]
fn exports_target_plain_string_is_the_package_entry() {
    let path = resolve(
        r#"{ "name": "@acme/kit", "exports": "./src/main.ts" }"#,
        &["packages/kit/src/main.ts"],
        "@acme/kit",
    );

    assert_eq!(
        path.expect("the entry resolves"),
        PathBuf::from("project/packages/kit/src/main.ts")
    );
}

#[test]
fn exports_target_root_condition_without_main_is_the_package_entry() {
    let path = resolve(
        r#"{ "name": "@acme/kit", "exports": { ".": { "default": "./src/main.ts" } } }"#,
        &["packages/kit/src/main.ts"],
        "@acme/kit",
    );

    assert_eq!(
        path.expect("the entry resolves"),
        PathBuf::from("project/packages/kit/src/main.ts")
    );
}

#[test]
fn exports_target_plain_string_to_a_built_file_resolves_to_its_source() {
    let path = resolve(
        r#"{ "name": "@acme/kit", "exports": "./lib/main.js" }"#,
        &["packages/kit/lib/main.ts"],
        "@acme/kit",
    );

    assert_eq!(
        path.expect("the entry resolves"),
        PathBuf::from("project/packages/kit/lib/main.ts")
    );
}

#[test]
fn exports_target_plain_string_to_a_missing_file_stays_unresolved() {
    let error = resolve(
        r#"{ "name": "@acme/kit", "exports": "./dist/main.js" }"#,
        &[],
        "@acme/kit",
    )
    .expect_err("no entry file exists");

    assert_eq!(
        error.message,
        "cannot resolve '@acme/kit' from 'project/apps/web/src/main.ts': \
         workspace package '@acme/kit' has no source entry file"
    );
}

#[test]
fn exports_target_json_subpath_resolves_to_the_json_file() {
    let path = resolve(
        r#"{ "name": "@acme/kit", "exports": { "./data.json": "./data.json" } }"#,
        &["packages/kit/data.json"],
        "@acme/kit/data.json",
    );

    assert_eq!(
        path.expect("the subpath resolves"),
        PathBuf::from("project/packages/kit/data.json")
    );
}

#[test]
fn exports_target_existing_javascript_subpath_resolves_to_the_file() {
    let path = resolve(
        r#"{ "name": "@acme/kit", "exports": { "./tool": "./tool.mjs" } }"#,
        &["packages/kit/tool.mjs"],
        "@acme/kit/tool",
    );

    assert_eq!(
        path.expect("the subpath resolves"),
        PathBuf::from("project/packages/kit/tool.mjs")
    );
}

#[test]
fn exports_target_json_subpath_to_a_missing_file_stays_unresolved() {
    let error = resolve(
        r#"{ "name": "@acme/kit", "exports": { "./data.json": "./data.json" } }"#,
        &[],
        "@acme/kit/data.json",
    )
    .expect_err("no file exists");

    assert_eq!(
        error.message,
        "cannot resolve '@acme/kit/data.json' from 'project/apps/web/src/main.ts': \
         workspace package '@acme/kit' has no source file for this subpath"
    );
}

#[test]
fn exports_target_relative_import_with_a_vite_query_resolves_without_the_query() {
    for (specifier, target) in [
        ("./helper.ts?raw", "project/apps/web/src/helper.ts"),
        ("./helper?url", "project/apps/web/src/helper.ts"),
        ("./helper?worker", "project/apps/web/src/helper.ts"),
        ("../lib/tool?inline", "project/apps/web/lib/tool.ts"),
        ("./helper?worker&inline", "project/apps/web/src/helper.ts"),
    ] {
        let path = resolve(
            r#"{ "name": "@acme/kit" }"#,
            &["apps/web/src/helper.ts", "apps/web/lib/tool.ts"],
            specifier,
        );

        assert_eq!(
            path.unwrap_or_else(|error| panic!("{specifier}: {}", error.message)),
            PathBuf::from(target)
        );
    }
}

#[test]
fn exports_target_relative_import_with_a_query_and_no_file_stays_unresolved() {
    for specifier in ["./missing?raw", "./missing?version=2", "./missing?"] {
        let error = resolve(
            r#"{ "name": "@acme/kit" }"#,
            &["apps/web/src/helper.ts"],
            specifier,
        )
        .expect_err("the import has no target");

        assert_eq!(
            error.message,
            format!(
                "cannot resolve '{specifier}' from 'project/apps/web/src/main.ts': \
                 no discovered source file matches the relative path"
            )
        );
    }
}

fn resolve_with_discovered_files(
    package_json: &str,
    files_on_disk: &[&str],
    discovered: &[&str],
    specifier: &str,
) -> Option<WorkspaceImport> {
    resolve_with_declared_entries(
        (None, None),
        package_json,
        files_on_disk,
        discovered,
        specifier,
    )
}

fn resolve_with_declared_entries(
    (types, main): (Option<&str>, Option<&str>),
    package_json: &str,
    files_on_disk: &[&str],
    discovered: &[&str],
    specifier: &str,
) -> Option<WorkspaceImport> {
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/kit/package.json", package_json);
    for file in files_on_disk {
        fs.add_file(&format!("project/{file}"), "");
    }
    let topology = WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![WorkspacePackage {
            name: "@acme/kit".to_string(),
            path: PathBuf::from("project/packages/kit"),
            main_entry: main.map(str::to_string),
            source_entry: types.map(str::to_string),
        }],
    );
    let discovered: FxHashSet<String> = discovered.iter().map(|file| file.to_string()).collect();
    resolve_workspace_import(
        specifier,
        &topology,
        Path::new("project"),
        &mut Interner::new(),
        &fs,
        Some(&discovered),
    )
}

#[test]
fn exports_target_build_output_outside_the_discovered_files_stays_unresolved() {
    let subpath = resolve_with_discovered_files(
        r#"{ "name": "@acme/kit", "exports": { ".": "./dist/main.js", "./sub": "./dist/sub.js" } }"#,
        &["packages/kit/dist/main.js", "packages/kit/dist/sub.js"],
        &[],
        "@acme/kit/sub",
    );
    let entry = resolve_with_discovered_files(
        r#"{ "name": "@acme/kit", "exports": { ".": "./dist/main.js", "./sub": "./dist/sub.js" } }"#,
        &["packages/kit/dist/main.js", "packages/kit/dist/sub.js"],
        &[],
        "@acme/kit",
    );

    assert_eq!(
        subpath,
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceSubpathMissing {
                package: "@acme/kit".to_string(),
            }
        ))
    );
    assert_eq!(
        entry,
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceEntryMissing {
                package: "@acme/kit".to_string(),
            }
        ))
    );
}

#[test]
fn exports_target_exact_file_in_the_discovered_files_resolves_to_the_file() {
    let resolved = resolve_with_discovered_files(
        r#"{ "name": "@acme/kit", "exports": { "./tool": "./tool.mjs" } }"#,
        &["packages/kit/tool.mjs"],
        &["packages/kit/tool.mjs"],
        "@acme/kit/tool",
    );

    match resolved {
        Some(WorkspaceImport::Source { path, .. }) => {
            assert_eq!(path, PathBuf::from("project/packages/kit/tool.mjs"));
        }
        other => panic!("expected a source file, got {other:?}"),
    }
}

const BUILT_PACKAGE_JSON: &str = r#"{
    "name": "@acme/kit",
    "main": "dist/index.js",
    "types": "dist/index.d.ts",
    "exports": {
        ".": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
        "./sub": "./dist/sub.js"
    }
}"#;
const BUILD_OUTPUT: [&str; 5] = [
    "packages/kit/src/index.ts",
    "packages/kit/dist/index.js",
    "packages/kit/dist/index.d.ts",
    "packages/kit/dist/sub.js",
    "packages/kit/dist/sub.d.ts",
];
const DECLARED_BUILD_ENTRIES: (Option<&str>, Option<&str>) =
    (Some("dist/index.d.ts"), Some("dist/index.js"));

fn source_path(resolved: Option<WorkspaceImport>) -> PathBuf {
    match resolved {
        Some(WorkspaceImport::Source { path, .. }) => path,
        other => panic!("expected a source file, got {other:?}"),
    }
}

#[test]
fn exports_target_declaration_output_outside_the_discovered_files_does_not_take_the_subpath() {
    let subpath = resolve_with_declared_entries(
        DECLARED_BUILD_ENTRIES,
        BUILT_PACKAGE_JSON,
        &BUILD_OUTPUT,
        &["packages/kit/src/index.ts"],
        "@acme/kit/sub",
    );

    assert_eq!(
        subpath,
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceSubpathMissing {
                package: "@acme/kit".to_string(),
            }
        ))
    );
}

#[test]
fn exports_target_declared_entries_outside_the_discovered_files_give_the_discovered_source() {
    let entry = resolve_with_declared_entries(
        DECLARED_BUILD_ENTRIES,
        BUILT_PACKAGE_JSON,
        &BUILD_OUTPUT,
        &["packages/kit/src/index.ts"],
        "@acme/kit",
    );

    assert_eq!(
        source_path(entry),
        PathBuf::from("project/packages/kit/src/index.ts")
    );
}

#[test]
fn exports_target_source_entry_probe_reads_the_discovered_files_only() {
    let entry = resolve_with_declared_entries(
        (None, None),
        r#"{ "name": "@acme/kit" }"#,
        &["packages/kit/src/index.ts", "packages/kit/lib/index.ts"],
        &["packages/kit/lib/index.ts"],
        "@acme/kit",
    );

    assert_eq!(
        source_path(entry),
        PathBuf::from("project/packages/kit/lib/index.ts")
    );
}

#[test]
fn exports_target_subpath_probe_reads_the_discovered_files_only() {
    let subpath = resolve_with_declared_entries(
        (None, None),
        r#"{ "name": "@acme/kit" }"#,
        &["packages/kit/tool.d.ts", "packages/kit/tool/index.ts"],
        &["packages/kit/tool/index.ts"],
        "@acme/kit/tool",
    );

    assert_eq!(
        source_path(subpath),
        PathBuf::from("project/packages/kit/tool/index.ts")
    );
}

#[test]
fn exports_target_declared_entries_in_the_discovered_files_stay_the_package_entry() {
    let discovered = BUILD_OUTPUT;
    let entry = resolve_with_declared_entries(
        DECLARED_BUILD_ENTRIES,
        BUILT_PACKAGE_JSON,
        &BUILD_OUTPUT,
        &discovered,
        "@acme/kit",
    );
    let subpath = resolve_with_declared_entries(
        DECLARED_BUILD_ENTRIES,
        BUILT_PACKAGE_JSON,
        &BUILD_OUTPUT,
        &discovered,
        "@acme/kit/sub",
    );

    assert_eq!(
        source_path(entry),
        PathBuf::from("project/packages/kit/dist/index.d.ts")
    );
    assert_eq!(
        source_path(subpath),
        PathBuf::from("project/packages/kit/dist/sub.d.ts")
    );
}

#[test]
fn exports_target_plain_subpath_to_an_existing_file_resolves_to_the_file() {
    for (specifier, file) in [
        ("@acme/kit/styles.css", "packages/kit/styles.css"),
        ("@acme/kit/data/table.json", "packages/kit/data/table.json"),
        ("@acme/kit/lib/tool.js", "packages/kit/lib/tool.js"),
    ] {
        let path = resolve(r#"{ "name": "@acme/kit" }"#, &[file], specifier);

        assert_eq!(
            path.unwrap_or_else(|error| panic!("{specifier}: {}", error.message)),
            PathBuf::from(format!("project/{file}"))
        );
    }
}

#[test]
fn exports_target_plain_subpath_prefers_the_source_next_to_a_javascript_file() {
    let path = resolve(
        r#"{ "name": "@acme/kit" }"#,
        &["packages/kit/lib/tool.js", "packages/kit/lib/tool.ts"],
        "@acme/kit/lib/tool.js",
    );

    assert_eq!(
        path.expect("the subpath resolves"),
        PathBuf::from("project/packages/kit/lib/tool.ts")
    );
}

#[test]
fn exports_target_plain_subpath_to_a_file_outside_the_discovered_files_stays_unresolved() {
    let subpath = resolve_with_discovered_files(
        r#"{ "name": "@acme/kit" }"#,
        &["packages/kit/dist/styles.css"],
        &[],
        "@acme/kit/dist/styles.css",
    );

    assert_eq!(
        subpath,
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceSubpathMissing {
                package: "@acme/kit".to_string(),
            }
        ))
    );
}
