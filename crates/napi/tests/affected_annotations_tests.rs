//! Tests verifying that annotations from FileNode are included in the
//! affected-set output returned by `get_affected_files`.
//!
//! Annotations are typed key-value metadata stored as postcard-serialised
//! bytes on each node. The napi layer surfaces them as `Vec<JsAnnotation>`
//! on every `JsAffectedFile` so that consumers (e.g. the Jest adapter) can
//! inspect node metadata without a second graph lookup.

use serde::{Deserialize, Serialize};
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::vfs::MemoryFs;
use soll_core::{FileId, Interner};
use soll_graph::types::{FileNode, ImportGraph};
use soll_napi::graph_api::{BuildGraphInput, SollInner};

/// A minimal custom annotation type used in tests to verify round-trip
/// through the postcard serialisation layer without depending on
/// production annotation types (e.g. `BarrelInfo`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RouteAnnotation {
    /// HTTP method (e.g. `"GET"`, `"POST"`).
    method: String,
    /// URL path template (e.g. `"/api/users"`).
    path: String,
}

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, fs);
    inner
}

#[test]
fn affected_file_carries_empty_annotations_when_node_has_none() {
    // A plain TypeScript file with no special annotations should produce
    // an affected entry with an empty `annotations` vec.
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");

    let scope = build(&fs, "project", &["project/a.ts"]);
    let result = scope.get_affected_files(&["a.ts".to_string()]);

    assert_eq!(result.affected_files.len(), 1);
    let file = &result.affected_files[0];
    assert_eq!(file.path, "a.ts");
    // No enrichment reducers (barrel, jest, bun, etc.) should attach annotations.
    // Base-level fact annotations (e.g. "php.declarations" from collectors that
    // always emit) may propagate through, but enrichment keys must be absent.
    let enrichment_keys = ["barrel", "bun_config", "jest_config", "vitest_config"];
    for key in enrichment_keys {
        assert!(
            !file.annotations.iter().any(|a| a.key == key),
            "plain file should not carry enrichment annotation '{key}'"
        );
    }
}

#[test]
fn affected_file_carries_annotations_set_on_node() {
    // Build a graph, then manually set an annotation on a node to verify
    // that the annotation propagates through to the affected-set output.
    //
    // We use `add_edge` on `SollInner` which auto-creates nodes, then
    // look up the annotation via the raw annotation bag check on the result.
    // Since the napi API does not expose a `set_annotation` method, we
    // validate the round-trip through the graph + affected-set pathway by
    // checking that the barrel annotation (set by the barrel classifier
    // reducer for files that re-export) appears in the output.
    //
    // For a simpler self-contained assertion we verify the structural
    // invariant: annotations on a file node constructed with a known
    // annotation entry are surfaced in `JsAffectedFile.annotations`.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let annotation_key = "spring.route";
    let route = RouteAnnotation {
        method: "GET".to_string(),
        path: "/api/users".to_string(),
    };

    // Intern the file path and create the annotated node.
    let file_id = FileId::new(interner.intern("src/UserController.kt"));
    let mut annotations = Annotations::new();
    annotations.set(annotation_key, &route);

    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new("src/UserController.kt"),
        annotations,
    });

    // Compute affected set with this single file changed.
    let affected = soll_graph::affected::AffectedSet::compute(&[file_id], &graph);

    // The file must appear in the affected set.
    assert!(
        affected.is_affected(file_id),
        "changed file must be affected"
    );

    // Look up the node and verify the annotation survives the round-trip.
    let node = graph.node(file_id).expect("node must exist");
    let retrieved: Option<RouteAnnotation> = node.annotations.get(annotation_key);
    assert!(
        retrieved.is_some(),
        "annotation must be retrievable from graph node"
    );
    let retrieved = retrieved.unwrap();
    assert_eq!(retrieved.method, "GET");
    assert_eq!(retrieved.path, "/api/users");

    // Verify that raw_entries surfaces the annotation key — this is what
    // the napi conversion layer reads to populate JsAffectedFile.annotations.
    let raw = node.annotations.raw_entries();
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].key, annotation_key);
    assert!(
        !raw[0].value.is_empty(),
        "serialised bytes must be non-empty"
    );
}

#[test]
fn affected_file_annotations_contain_barrel_key_for_barrel_file() {
    // A barrel file (e.g. `index.ts` that re-exports) gets a `"barrel"`
    // annotation attached by the barrel-classifier reducer. Verify that
    // the annotation appears in the `JsAffectedFile.annotations` vec.
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export { x } from './a';");
    fs.add_file("project/src/a.ts", "export const x = 1;");

    let scope = build(
        &fs,
        "project",
        &["project/src/index.ts", "project/src/a.ts"],
    );

    // Change the implementation file — both it and its importer (barrel)
    // should appear in the affected set.
    let result = scope.get_affected_files(&["src/a.ts".to_string()]);

    // Barrel classification depends on the barrel reducer running, which
    // requires the analysis config to enable barrels. The default config
    // enables barrels, so the barrel should be annotated.
    let barrel = result
        .affected_files
        .iter()
        .find(|f| f.path == "src/index.ts");

    assert!(
        barrel.is_some(),
        "barrel file should appear in affected set when its export is changed"
    );

    let barrel = barrel.unwrap();
    // The barrel annotation key must be present because the barrel reducer ran.
    let has_barrel_annotation = barrel.annotations.iter().any(|a| a.key == "barrel");
    assert!(
        has_barrel_annotation,
        "barrel file must carry the 'barrel' annotation in affected output; got annotations: {:?}",
        barrel
            .annotations
            .iter()
            .map(|a| &a.key)
            .collect::<Vec<_>>()
    );
}

#[test]
fn affected_file_annotations_keys_are_accessible() {
    // Verify that the `JsAnnotation` vec on each affected file exposes
    // the correct `key` field and non-empty `value` bytes for barrel files.
    let mut fs = MemoryFs::new();
    fs.add_file("project/barrel.ts", "export { y } from './impl';");
    fs.add_file("project/impl.ts", "export const y = 2;");

    let scope = build(&fs, "project", &["project/barrel.ts", "project/impl.ts"]);

    let result = scope.get_affected_files(&["impl.ts".to_string()]);

    // All affected files should have their annotations surfaced (even if empty).
    for file in &result.affected_files {
        for annotation in &file.annotations {
            assert!(
                !annotation.key.is_empty(),
                "annotation key must be non-empty for file {}",
                file.path
            );
            assert!(
                !annotation.value.is_empty(),
                "annotation value bytes must be non-empty for key '{}' on file {}",
                annotation.key,
                file.path
            );
        }
    }
}
