//! Tests for `AffectedSet::union_extend` — merging extra file ids into an
//! already-computed affected set (used by the F-1 conservative-deopt path
//! to over-select a manifest's package/workspace scope without dropping the
//! BFS-derived result).

use std::path::PathBuf;

use soll_core::annotations::Annotations;
use soll_core::ids::FileId;
use soll_core::interner::{Interner, InternerExt};
use soll_core::path::RootRelativePath;
use soll_graph::affected::AffectedSet;
use soll_graph::types::{FileNode, ImportGraph};

fn add_file(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
    let id = FileId::new(interner.intern_path(&PathBuf::from(path)));
    graph.add_node(FileNode {
        file_id: id,
        path: RootRelativePath::new(path),
        annotations: Annotations::new(),
    });
    id
}

#[test]
fn union_extend_adds_extra_files_to_an_existing_affected_set() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");

    let mut affected = AffectedSet::compute(&[id_a], &graph);
    assert!(!affected.is_affected(id_b));

    affected.union_extend([id_b]);

    assert!(affected.is_affected(id_a));
    assert!(affected.is_affected(id_b));
}
