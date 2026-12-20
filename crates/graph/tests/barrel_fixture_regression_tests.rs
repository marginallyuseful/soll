//! Regression tests for false negatives of the barrel filter.
//!
//! The sources are the fixture that exposed three false negatives, and the
//! assertions follow the symbol-level reference model of the bounded soundness
//! check in `barrel_soundness`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use soll_core::{MemoryFs, WorkspaceTopology};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;

const FIXTURE: [(&str, &str); 16] = [
    ("c", "export const x = 1;\nexport const a = 2;\n"),
    ("d", "export default function d() { return 1; }\n"),
    ("h", "export const helper = () => 1;\n"),
    (
        "m",
        "import { helper } from './h';\nexport const f = () => helper();\nexport { x } from './c';\n",
    ),
    (
        "u_alias",
        "import { x as y } from './z';\nexport const u = y;\n",
    ),
    (
        "u_default",
        "import D from './zd';\nexport const ud = D();\n",
    ),
    (
        "u_ns",
        "import * as ns from './z';\nexport const n = ns.x;\n",
    ),
    (
        "uu_level",
        "import { b } from './zz';\nexport const uu = b;\n",
    ),
    ("v1", "import { a } from './c';\nexport const b1 = a;\n"),
    ("v2", "import { b1 } from './v1';\nexport const b2 = b1;\n"),
    ("v_plain", "import { x } from './z';\nexport const v = x;\n"),
    ("w", "import { b2 } from './v2';\nexport const b = b2;\n"),
    (
        "w_mixed",
        "import { f } from './m';\nexport const w = f();\n",
    ),
    ("z", "export { x } from './c';\n"),
    ("zd", "export { default } from './d';\n"),
    (
        "zz",
        "export { a } from './c';\nexport { b } from './w';\n",
    ),
];

fn build(files: &[(&str, &str)]) -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    let mut paths: Vec<PathBuf> = Vec::new();
    for (name, source) in files {
        let path = format!("/p/src/{name}.ts");
        fs.add_file(&path, source);
        paths.push(path.into());
    }
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: &fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    FactsPipelineBuilder::new()
        .with_registry(FactCollectorRegistry::new())
        .build(&input, &mut ReducerCache::new())
        .0
}

fn affected_by(files: &[(&str, &str)], changed: &str) -> BTreeSet<String> {
    let result = build(files);
    let id = result
        .interner
        .lookup(&format!("src/{changed}.ts"))
        .map(soll_core::FileId::new)
        .expect("changed file is in the graph");
    let set = AffectedSet::compute(&[id], &result.graph, SelectionTask::default());
    set.all_files()
        .iter()
        .map(|file| {
            let path = file.resolve(&result.interner);
            path.trim_start_matches("src/")
                .trim_end_matches(".ts")
                .to_owned()
        })
        .collect()
}

fn names(files: &[&str]) -> BTreeSet<String> {
    files.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn import_alias_of_a_reexported_name_is_affected() {
    let affected = affected_by(&FIXTURE, "c");
    assert!(
        affected.contains("u_alias"),
        "import {{ x as y }} reads x through the re-export in z: {affected:?}"
    );
}

#[test]
fn reexport_source_that_joins_after_the_barrel_is_affected() {
    let affected = affected_by(&FIXTURE, "c");
    assert!(
        affected.contains("uu_level"),
        "zz re-exports b from w, and w depends on c through v2 and v1: {affected:?}"
    );
}

#[test]
fn local_export_of_a_barrel_with_imports_is_affected() {
    let affected = affected_by(&FIXTURE, "h");
    assert_eq!(
        affected,
        names(&["h", "m", "w_mixed"]),
        "m exports f, which depends on the import of helper from h"
    );
}

#[test]
fn fixture_selection_matches_the_symbol_level_model() {
    assert_eq!(
        affected_by(&FIXTURE, "c"),
        names(&["c", "m", "u_alias", "u_ns", "uu_level", "v1", "v2", "v_plain", "w", "z", "zz"])
    );
    assert_eq!(affected_by(&FIXTURE, "d"), names(&["d", "u_default", "zd"]));
}

fn edge_names(files: &[(&str, &str)], from: &str, to: &str) -> Option<Vec<String>> {
    let result = build(files);
    let id = |name: &str| {
        result
            .interner
            .lookup(&format!("src/{name}.ts"))
            .map(soll_core::FileId::new)
            .expect("file is in the graph")
    };
    let (from, to) = (id(from), id(to));
    let edge = result
        .graph
        .imports(from)
        .find(|edge| edge.to == to)
        .expect("edge exists");
    edge.symbol_flow.as_ref().map(|flow| {
        flow.names
            .iter()
            .map(|name| name.resolve(&result.interner).to_owned())
            .collect()
    })
}

#[test]
fn import_edge_lists_the_imported_name_not_the_alias() {
    let files = [
        ("a", "export const x = 1;"),
        ("b", "import { x as y } from './a';"),
    ];
    assert_eq!(edge_names(&files, "b", "a"), Some(vec!["x".to_owned()]));
}

#[test]
fn default_import_lists_the_default_name() {
    let files = [
        ("a", "export default 1;"),
        ("b", "import D, { x } from './a';"),
    ];
    assert_eq!(
        edge_names(&files, "b", "a"),
        Some(vec!["default".to_owned(), "x".to_owned()])
    );
}

#[test]
fn aliased_reexport_edge_lists_the_exported_and_the_source_name() {
    let files = [
        ("a", "export const x = 1;"),
        ("b", "export { x as y } from './a';"),
    ];
    assert_eq!(
        edge_names(&files, "b", "a"),
        Some(vec!["y".to_owned(), "x".to_owned()])
    );
}

#[test]
fn import_edges_of_a_file_with_local_exports_and_reexports_list_no_name() {
    let files = [
        ("a", "export const x = 1;"),
        ("c", "export const y = 1;"),
        (
            "b",
            "import { x } from './a';\nexport const z = x;\nexport { y } from './c';",
        ),
    ];
    assert_eq!(edge_names(&files, "b", "a"), None);
    assert_eq!(edge_names(&files, "b", "c"), Some(vec!["y".to_owned()]));
}
