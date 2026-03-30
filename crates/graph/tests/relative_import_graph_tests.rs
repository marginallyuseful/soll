/// Graph-level integration tests for relative import resolution (plan 10, REL-003).
///
/// Verifies that the graph builder and resolver produce matching FileIds so that
/// resolved imports always connect to registered graph nodes.
use filescope_core::ids::FileId;
use filescope_core::vfs::OsFs;
use filescope_core::workspace::WorkspaceTopology;
use filescope_graph::build::GraphBuilder;
use filescope_resolver::typescript::TypeScriptResolver;
use std::fs;
use tempfile::tempdir;

#[test]
fn resolver_and_graph_builder_produce_matching_file_ids() {
    // Verifies that when the graph builder registers nodes using absolute paths
    // and the resolver resolves relative imports, the FileIds match.
    let dir = tempdir().unwrap();

    // Create a small project.
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("main.ts"), r#"import { helper } from "./utils";"#).unwrap();
    fs::write(src.join("utils.ts"), "export const helper = 1;").unwrap();

    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let files = vec![src.join("main.ts"), src.join("utils.ts")];

    let result = GraphBuilder::new().build(&files, &resolver, &OsFs);

    // The graph should have an edge from main.ts to utils.ts.
    let main_id = result
        .interner
        .lookup(src.join("main.ts").to_string_lossy().as_ref())
        .map(FileId::new);
    let utils_id = result
        .interner
        .lookup(src.join("utils.ts").to_string_lossy().as_ref())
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
    let dir = tempdir().unwrap();

    let src_a = dir.path().join("src/a");
    let src_b = dir.path().join("src/b");
    fs::create_dir_all(&src_a).unwrap();
    fs::create_dir_all(&src_b).unwrap();
    fs::write(src_a.join("foo.ts"), r#"import { bar } from "../b/bar";"#).unwrap();
    fs::write(src_b.join("bar.ts"), "export const bar = 1;").unwrap();

    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let files = vec![src_a.join("foo.ts"), src_b.join("bar.ts")];

    let result = GraphBuilder::new().build(&files, &resolver, &OsFs);

    // Check that the edge exists (foo.ts -> bar.ts).
    let foo_id = result
        .interner
        .lookup(src_a.join("foo.ts").to_string_lossy().as_ref())
        .map(FileId::new);
    let bar_id = result
        .interner
        .lookup(src_b.join("bar.ts").to_string_lossy().as_ref())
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

    let dir = tempdir().unwrap();

    // Create @scope/server package with a subpath file.
    let server_dir = dir.path().join("packages/server");
    fs::create_dir_all(server_dir.join("src/adapters")).unwrap();
    fs::write(
        server_dir.join("package.json"),
        r#"{
            "name": "@scope/server",
            "main": "src/index.ts",
            "exports": {
                ".": "./src/index.ts",
                "./adapters/fetch": "./src/adapters/fetch.ts"
            }
        }"#,
    )
    .unwrap();
    fs::write(server_dir.join("src/index.ts"), "export const server = {};").unwrap();
    fs::write(
        server_dir.join("src/adapters/fetch.ts"),
        "export const fetchAdapter = {};",
    )
    .unwrap();

    // Create app file that imports a subpath.
    let app_dir = dir.path().join("apps/web/src");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        app_dir.join("main.ts"),
        r#"import { fetchAdapter } from "@scope/server/adapters/fetch";"#,
    )
    .unwrap();

    let topology = WorkspaceTopology::new(
        dir.path().to_path_buf(),
        vec![WorkspacePackage {
            name: "@scope/server".to_string(),
            path: server_dir.clone(),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: Some("src/index.ts".to_string()),
        }],
    );

    let resolver = TypeScriptResolver::new(topology);

    let files = vec![
        app_dir.join("main.ts"),
        server_dir.join("src/index.ts"),
        server_dir.join("src/adapters/fetch.ts"),
    ];

    let result = GraphBuilder::new().build(&files, &resolver, &OsFs);

    // main.ts should have an edge to adapters/fetch.ts.
    let main_id = result
        .interner
        .lookup(app_dir.join("main.ts").to_string_lossy().as_ref())
        .map(FileId::new);
    let fetch_id = result
        .interner
        .lookup(
            server_dir
                .join("src/adapters/fetch.ts")
                .to_string_lossy()
                .as_ref(),
        )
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
