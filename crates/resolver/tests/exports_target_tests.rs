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
    for specifier in ["./missing?raw", "./helper?version=2", "./helper?"] {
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
            main_entry: None,
            source_entry: None,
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
