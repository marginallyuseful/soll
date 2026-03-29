use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::Interner;
use filescope_resolver::types::{Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn make_workspace(root: &Path) -> WorkspaceTopology {
    // Create libs/logger with package.json and source file.
    let logger_dir = root.join("libs/logger");
    fs::create_dir_all(logger_dir.join("src")).unwrap();
    fs::write(
        logger_dir.join("package.json"),
        r#"{ "name": "@scope/logger", "main": "src/index.ts" }"#,
    )
    .unwrap();
    fs::write(logger_dir.join("src/index.ts"), "export class PLogger {}").unwrap();

    // Create libs/env-config with package.json and source file.
    let env_dir = root.join("libs/env-config");
    fs::create_dir_all(env_dir.join("src")).unwrap();
    fs::write(
        env_dir.join("package.json"),
        r#"{ "name": "@scope/env-config", "main": "src/index.ts" }"#,
    )
    .unwrap();
    fs::write(env_dir.join("src/index.ts"), "export const config = {};").unwrap();

    // Create app source files.
    let app_dir = root.join("apps/automerge/src");
    fs::create_dir_all(app_dir.join("clients")).unwrap();
    fs::write(app_dir.join("logger.ts"), "export const log = () => {};").unwrap();
    fs::write(
        app_dir.join("clients/github-pull-request.ts"),
        "export class GitHubPR {}",
    )
    .unwrap();

    // Create a queries directory with index.ts
    let queries_dir = app_dir.join("queries");
    fs::create_dir_all(&queries_dir).unwrap();
    fs::write(queries_dir.join("index.ts"), "export const q = {};").unwrap();

    WorkspaceTopology::new(
        root.to_path_buf(),
        vec![
            WorkspacePackage {
                name: "@scope/logger".to_string(),
                path: logger_dir,
                main_entry: Some("src/index.ts".to_string()),
                source_entry: None,
            },
            WorkspacePackage {
                name: "@scope/env-config".to_string(),
                path: env_dir,
                main_entry: Some("src/index.ts".to_string()),
                source_entry: None,
            },
        ],
    )
}

// -- Relative imports --

#[test]
fn typescript_resolver_relative_import_with_probing() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // From apps/automerge/src/clients/github-pull-request.ts, import ../logger
    let from = dir
        .path()
        .join("apps/automerge/src/clients/github-pull-request.ts");
    let result = resolver.resolve("../logger", &from, &mut interner).unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("apps/automerge/src/logger.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_subdirectory() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // From apps/automerge/src/index.ts, import ./clients/github-pull-request
    let index_ts = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&index_ts, "").unwrap();
    let result = resolver
        .resolve("./clients/github-pull-request", &index_ts, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                dir.path()
                    .join("apps/automerge/src/clients/github-pull-request.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_index_file() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // From apps/automerge/src/clients/foo.ts, import ../queries (resolves to queries/index.ts)
    let from = dir.path().join("apps/automerge/src/clients/foo.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("../queries", &from, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("apps/automerge/src/queries/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_not_found() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver.resolve("./nonexistent", &from, &mut interner);
    assert!(result.is_err());
}

// -- Relative imports with JS extensions --

#[test]
fn typescript_resolver_relative_import_js_extension_to_ts() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // logger.ts exists in the workspace; importing ../logger.js should resolve to it.
    let from = dir
        .path()
        .join("apps/automerge/src/clients/github-pull-request.ts");
    let result = resolver
        .resolve("../logger.js", &from, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("apps/automerge/src/logger.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_js_extension_subdirectory() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // From index.ts, import ./clients/github-pull-request.js should resolve to .ts
    let index_ts = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&index_ts, "").unwrap();
    let result = resolver
        .resolve("./clients/github-pull-request.js", &index_ts, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                dir.path()
                    .join("apps/automerge/src/clients/github-pull-request.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_js_extension_index() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // import ./queries/index.js should resolve to ./queries/index.ts
    let from = dir.path().join("apps/automerge/src/clients/foo.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("../queries/index.js", &from, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("apps/automerge/src/queries/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// -- Workspace package imports --

#[test]
fn typescript_resolver_workspace_package_logger() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("@scope/logger", &from, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("libs/logger/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_workspace_package_env_config() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/env.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("@scope/env-config", &from, &mut interner)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("libs/env-config/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// -- External packages --

#[test]
fn typescript_resolver_external_package() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver.resolve("zod", &from, &mut interner).unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "zod".to_string()
        }
    );
}

#[test]
fn typescript_resolver_scoped_external_package() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("@octokit/graphql", &from, &mut interner)
        .unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "@octokit/graphql".to_string()
        }
    );
}

#[test]
fn typescript_resolver_external_with_subpath() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver
        .resolve("@actions/core", &from, &mut interner)
        .unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "@actions/core".to_string()
        }
    );
}

// -- Trait object safety --

#[test]
fn typescript_resolver_as_dyn_resolve() {
    let dir = tempdir().unwrap();
    let topology = make_workspace(dir.path());
    let resolver: Box<dyn Resolve> = Box::new(TypeScriptResolver::new(topology));
    let mut interner = Interner::new();

    let from = dir.path().join("apps/automerge/src/index.ts");
    fs::write(&from, "").unwrap();
    let result = resolver.resolve("zod", &from, &mut interner).unwrap();
    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "zod".to_string()
        }
    );
}
