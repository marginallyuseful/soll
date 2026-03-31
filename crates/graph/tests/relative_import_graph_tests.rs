/// Graph-level integration tests for relative import resolution (plan 10, REL-003).
///
/// Verifies that the graph builder and resolver produce matching FileIds so that
/// resolved imports always connect to registered graph nodes.
use filescope_core::ids::FileId;
use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::WorkspaceTopology;
use filescope_graph::build::GraphBuilder;
use filescope_resolver::typescript::TypeScriptResolver;
use std::path::PathBuf;

#[test]
fn resolver_and_graph_builder_produce_matching_file_ids() {
    // Verifies that when the graph builder registers nodes using absolute paths
    // and the resolver resolves relative imports, the FileIds match.
    let mut fs = MemoryFs::new();

    fs.add_file(
        "project/src/main.ts",
        r#"import { helper } from "./utils";"#,
    );
    fs.add_file("project/src/utils.ts", "export const helper = 1;");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let files = vec![
        PathBuf::from("project/src/main.ts"),
        PathBuf::from("project/src/utils.ts"),
    ];

    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    // The graph should have an edge from main.ts to utils.ts.
    let main_id = result
        .interner
        .lookup("project/src/main.ts")
        .map(FileId::new);
    let utils_id = result
        .interner
        .lookup("project/src/utils.ts")
        .map(FileId::new);

    assert!(main_id.is_some(), "main.ts should be in the interner");
    assert!(utils_id.is_some(), "utils.ts should be in the interner");

    let main_id = main_id.unwrap();
    let utils_id = utils_id.unwrap();

    let imports = result.graph.imports(main_id);
    let target_ids: Vec<_> = imports.iter().map(|e| e.to).collect();
    assert!(
        target_ids.contains(&utils_id),
        "main.ts should have an edge to utils.ts. Edges: {:?}, looking for utils_id={:?}",
        target_ids,
        utils_id
    );
}

#[test]
fn resolver_and_graph_builder_match_with_parent_dir_paths() {
    // When resolved paths contain .. components, the graph builder and resolver
    // should still produce matching FileIds.
    let mut fs = MemoryFs::new();

    fs.add_file("project/src/a/foo.ts", r#"import { bar } from "../b/bar";"#);
    fs.add_file("project/src/b/bar.ts", "export const bar = 1;");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let files = vec![
        PathBuf::from("project/src/a/foo.ts"),
        PathBuf::from("project/src/b/bar.ts"),
    ];

    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    // Check that the edge exists (foo.ts -> bar.ts).
    let foo_id = result
        .interner
        .lookup("project/src/a/foo.ts")
        .map(FileId::new);
    let bar_id = result
        .interner
        .lookup("project/src/b/bar.ts")
        .map(FileId::new);

    assert!(foo_id.is_some(), "foo.ts should be in the interner");
    assert!(bar_id.is_some(), "bar.ts should be in the interner");

    let foo_id = foo_id.unwrap();
    let bar_id = bar_id.unwrap();

    let imports = result.graph.imports(foo_id);
    let target_ids: Vec<_> = imports.iter().map(|e| e.to).collect();
    assert!(
        target_ids.contains(&bar_id),
        "foo.ts should have an edge to bar.ts. Edges: {:?}, looking for bar_id={:?}",
        target_ids,
        bar_id
    );
}

#[test]
fn workspace_subpath_import_creates_graph_edge() {
    // Integration test: a workspace package subpath import should create a
    // graph edge from the importing file to the resolved file within the package.
    use filescope_core::workspace::WorkspacePackage;

    let mut fs = MemoryFs::new();

    fs.add_file(
        "project/packages/server/package.json",
        r#"{
            "name": "@scope/server",
            "main": "src/index.ts",
            "exports": {
                ".": "./src/index.ts",
                "./adapters/fetch": "./src/adapters/fetch.ts"
            }
        }"#,
    );
    fs.add_file(
        "project/packages/server/src/index.ts",
        "export const server = {};",
    );
    fs.add_file(
        "project/packages/server/src/adapters/fetch.ts",
        "export const fetchAdapter = {};",
    );
    fs.add_file(
        "project/apps/web/src/main.ts",
        r#"import { fetchAdapter } from "@scope/server/adapters/fetch";"#,
    );

    let topology = WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![WorkspacePackage {
            name: "@scope/server".to_string(),
            path: PathBuf::from("project/packages/server"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: Some("src/index.ts".to_string()),
        }],
    );

    let resolver = TypeScriptResolver::new(topology);

    let files = vec![
        PathBuf::from("project/apps/web/src/main.ts"),
        PathBuf::from("project/packages/server/src/index.ts"),
        PathBuf::from("project/packages/server/src/adapters/fetch.ts"),
    ];

    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    // main.ts should have an edge to adapters/fetch.ts.
    let main_id = result
        .interner
        .lookup("project/apps/web/src/main.ts")
        .map(FileId::new);
    let fetch_id = result
        .interner
        .lookup("project/packages/server/src/adapters/fetch.ts")
        .map(FileId::new);

    assert!(main_id.is_some(), "main.ts should be in the interner");
    assert!(
        fetch_id.is_some(),
        "adapters/fetch.ts should be in the interner"
    );

    let main_id = main_id.unwrap();
    let fetch_id = fetch_id.unwrap();

    let imports = result.graph.imports(main_id);
    let target_ids: Vec<_> = imports.iter().map(|e| e.to).collect();
    assert!(
        target_ids.contains(&fetch_id),
        "main.ts should have an edge to adapters/fetch.ts. Edges: {:?}, looking for fetch_id={:?}",
        target_ids,
        fetch_id
    );
}
