//! Runs soll on rendered source text: parse, resolve, graph build and affected set.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::{FileEdge, ImportGraph};
use soll_graph::SelectionTask;

use crate::model::Project;

pub struct Built {
    pub graph: ImportGraph,
    pub ids: Vec<FileId>,
}

pub fn build(sources: &[String]) -> Built {
    let mut fs = MemoryFs::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let path = format!("/p/src/f{index}.ts");
        fs.add_file(&path, source);
        files.push(path.into());
    }
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &files,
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
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_registry(FactCollectorRegistry::new())
        .build(&input, &mut ReducerCache::new());
    let ids = (0..sources.len())
        .map(|index| {
            let path = format!("src/f{index}.ts");
            FileId::new(result.interner.lookup(&path).expect("file is interned"))
        })
        .collect();
    Built {
        graph: result.graph,
        ids,
    }
}

pub fn assert_edges_match_model(built: &Built, project: &Project, sources: &[String]) {
    let index_of = |id: FileId| built.ids.iter().position(|&known| known == id);
    let mut expected: Vec<(usize, Option<usize>)> = Vec::new();
    for (file, stmts) in project.iter().enumerate() {
        for target in stmts.iter().filter_map(|stmt| stmt.target()) {
            expected.push((file, Some(target)));
        }
    }
    let mut actual: Vec<(usize, Option<usize>)> = built
        .graph
        .edge_arena()
        .iter()
        .map(|edge| (index_of(edge.from).expect("known file"), index_of(edge.to)))
        .collect();
    expected.sort();
    actual.sort();
    assert_eq!(
        expected, actual,
        "soll built unexpected edges for sources {sources:?}"
    );
}

/// Every graph that soll can build from the same facts. The facts map is a
/// hash map, so the order of edges in one target's reverse list varies between
/// runs. Each returned graph has one order of those reverse lists.
pub fn edge_orders(graph: &ImportGraph) -> Vec<ImportGraph> {
    let edges = graph.edge_arena();
    let mut groups: Vec<(FileId, Vec<usize>)> = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        match groups.iter_mut().find(|(to, _)| *to == edge.to) {
            Some((_, members)) => members.push(index),
            None => groups.push((edge.to, vec![index])),
        }
    }
    let group_orders: Vec<Vec<Vec<usize>>> = groups
        .iter()
        .map(|(_, members)| permutations(members))
        .collect();

    let mut graphs = Vec::new();
    let mut choice = vec![0usize; groups.len()];
    loop {
        let mut ordered = ImportGraph::new();
        for node in graph.nodes_by_path() {
            ordered.add_node(node.clone());
        }
        for (group, &pick) in group_orders.iter().zip(&choice) {
            for &index in &group[pick] {
                ordered.add_edge(FileEdge::clone(&edges[index]));
            }
        }
        graphs.push(ordered);

        let mut digit = 0;
        loop {
            if digit == choice.len() {
                return graphs;
            }
            choice[digit] += 1;
            if choice[digit] < group_orders[digit].len() {
                break;
            }
            choice[digit] = 0;
            digit += 1;
        }
    }
}

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for (index, &item) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(index);
        for mut tail in permutations(&rest) {
            tail.insert(0, item);
            out.push(tail);
        }
    }
    out
}

pub fn affected(graph: &ImportGraph, ids: &[FileId], changed: usize) -> Vec<bool> {
    let set = AffectedSet::compute_with_deps(
        &[ids[changed]],
        &HashSet::new(),
        graph,
        SelectionTask::default(),
    );
    ids.iter().map(|&id| set.is_affected(id)).collect()
}
