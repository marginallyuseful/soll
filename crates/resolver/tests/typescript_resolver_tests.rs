use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::Interner;
use filescope_resolver::types::{Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;
use std::path::PathBuf;

fn make_workspace(fs: &mut MemoryFs) -> WorkspaceTopology {
    // Create libs/logger with package.json and source file.
    fs.add_file(
        "project/libs/logger/package.json",
        r#"{ "name": "@scope/logger", "main": "src/index.ts" }"#,
    );
    fs.add_file(
        "project/libs/logger/src/index.ts",
        "export class PLogger {}",
    );

    // Create libs/env-config with package.json and source file.
    fs.add_file(
        "project/libs/env-config/package.json",
        r#"{ "name": "@scope/env-config", "main": "src/index.ts" }"#,
    );
    fs.add_file(
        "project/libs/env-config/src/index.ts",
        "export const config = {};",
    );

    // Create app source files.
    fs.add_file(
        "project/apps/automerge/src/logger.ts",
        "export const log = () => {};",
    );
    fs.add_file(
        "project/apps/automerge/src/clients/github-pull-request.ts",
        "export class GitHubPR {}",
    );

    // Create a queries directory with index.ts
    fs.add_file(
        "project/apps/automerge/src/queries/index.ts",
        "export const q = {};",
    );

    WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![
            WorkspacePackage {
                name: "@scope/logger".to_string(),
                path: PathBuf::from("project/libs/logger"),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: None,
            },
            WorkspacePackage {
                name: "@scope/env-config".to_string(),
                path: PathBuf::from("project/libs/env-config"),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: None,
            },
        ],
    )
}

// -- Relative imports --

#[test]
fn typescript_resolver_relative_import_with_probing() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // From apps/automerge/src/clients/github-pull-request.ts, import ../logger
    let from = PathBuf::from("project/apps/automerge/src/clients/github-pull-request.ts");
    let result = resolver
        .resolve("../logger", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/apps/automerge/src/logger.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_subdirectory() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // From apps/automerge/src/index.ts, import ./clients/github-pull-request
    let index_ts = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver
        .resolve(
            "./clients/github-pull-request",
            &index_ts,
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("project/apps/automerge/src/clients/github-pull-request.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_index_file() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // From apps/automerge/src/clients/foo.ts, import ../queries (resolves to queries/index.ts)
    let from = PathBuf::from("project/apps/automerge/src/clients/foo.ts");
    fs.add_file("project/apps/automerge/src/clients/foo.ts", "");
    let result = resolver
        .resolve("../queries", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("project/apps/automerge/src/queries/index.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_relative_import_not_found() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver.resolve("./nonexistent", &from, &mut interner, &fs);
    assert!(result.is_err());
}

// -- Workspace package imports --

#[test]
fn typescript_resolver_workspace_package_logger() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver
        .resolve("@scope/logger", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/libs/logger/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn typescript_resolver_workspace_package_env_config() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/env.ts");
    fs.add_file("project/apps/automerge/src/env.ts", "");
    let result = resolver
        .resolve("@scope/env-config", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/libs/env-config/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// -- External packages --

#[test]
fn typescript_resolver_external_package() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver.resolve("zod", &from, &mut interner, &fs).unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "zod".to_string()
        }
    );
}

#[test]
fn typescript_resolver_scoped_external_package() {
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver
        .resolve("@octokit/graphql", &from, &mut interner, &fs)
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
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver
        .resolve("@actions/core", &from, &mut interner, &fs)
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
    let mut fs = MemoryFs::new();
    let topology = make_workspace(&mut fs);
    let resolver: Box<dyn Resolve> =
        Box::new(TypeScriptResolver::new(topology, PathBuf::from("project")));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/automerge/src/index.ts");
    fs.add_file("project/apps/automerge/src/index.ts", "");
    let result = resolver.resolve("zod", &from, &mut interner, &fs).unwrap();
    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "zod".to_string()
        }
    );
}
