//! Built-in plugin for the Python import cycle check.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use serde::Serialize;
use soll_core::category::{FileCategory, Language};
use soll_facts::custom::traits::FactCollector;
use soll_graph::cycles::detect_cycles;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::types::{EdgeKind, FileEdge, ImportGraph};

use super::cycle_baseline::read_baseline;
use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

const BASELINE_FILE: &str = "python-cycles.baseline.json";

type Cycle = BTreeSet<String>;

/// A cycle that the baseline does not allow, with the files that the baseline does not know.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StaleCycle {
    cycle: Cycle,
    new_files: Cycle,
}

/// Output of `soll check python-cycles`.
///
/// `stale` has each cycle that is not inside one baseline cycle. `removable` has each baseline
/// cycle that is not a current cycle, so a cycle that went away or shrank.
#[derive(Debug, Serialize)]
struct CycleReport {
    cycles: Vec<Cycle>,
    stale: Vec<StaleCycle>,
    removable: Vec<Cycle>,
}

/// Reports the runtime import cycles of Python files, also the imports inside a function.
/// A cycle of n files makes a change in one member select the dependents of all n members.
/// The baseline is `python-cycles.baseline.json` at the repository root: a list of cycles, each a list of paths.
#[derive(Debug)]
pub struct PythonCyclesPlugin;

impl Plugin for PythonCyclesPlugin {
    fn name(&self) -> &str {
        "python-cycles"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        self.try_affected_projection(ctx).ok().flatten()
    }

    fn try_affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        let baseline = read_baseline(ctx.root, BASELINE_FILE)?;
        let cycles = python_import_cycles(ctx.graph);
        Ok(Some(Box::new(CycleReport::compare(cycles, &baseline))))
    }
}

impl CycleReport {
    fn compare(cycles: Vec<Cycle>, baseline: &[Cycle]) -> Self {
        let baselined_files: BTreeSet<&String> = baseline.iter().flatten().collect();
        let stale = cycles
            .iter()
            .filter(|cycle| !baseline.iter().any(|allowed| cycle.is_subset(allowed)))
            .map(|cycle| StaleCycle {
                cycle: cycle.clone(),
                new_files: cycle
                    .iter()
                    .filter(|file| !baselined_files.contains(file))
                    .cloned()
                    .collect(),
            })
            .collect();
        let removable: BTreeSet<Cycle> = baseline
            .iter()
            .filter(|allowed| !cycles.contains(allowed))
            .cloned()
            .collect();
        Self {
            cycles,
            stale,
            removable: removable.into_iter().collect(),
        }
    }
}

fn python_import_cycles(graph: &ImportGraph) -> Vec<Cycle> {
    let runtime_graph = python_runtime_import_graph(graph);
    let cycles: BTreeSet<Cycle> = detect_cycles(&runtime_graph)
        .into_iter()
        .map(|cycle| {
            cycle
                .path
                .iter()
                .filter_map(|file| runtime_graph.node(*file))
                .map(|node| node.path.as_str().to_owned())
                .collect()
        })
        .collect();
    cycles.into_iter().collect()
}

fn python_runtime_import_graph(graph: &ImportGraph) -> ImportGraph {
    let mut runtime_graph = ImportGraph::new();
    let python_nodes = || {
        graph
            .nodes_by_path()
            .filter(|node| is_python_file(node.path.as_str()))
    };
    for node in python_nodes() {
        runtime_graph.add_node(node.clone());
    }
    for node in python_nodes() {
        for edge in graph
            .imports(node.file_id)
            .filter(|edge| is_import_between_python_files(graph, edge))
        {
            runtime_graph.add_edge(edge.clone());
        }
    }
    runtime_graph
}

fn is_import_between_python_files(graph: &ImportGraph, edge: &FileEdge) -> bool {
    let is_runtime = !edge.is_type_only && edge.kind != EdgeKind::TypeOnly;
    let is_import_statement = edge.raw_specifier.is_some();
    let targets_python = graph
        .node(edge.to)
        .is_some_and(|node| is_python_file(node.path.as_str()));
    is_runtime && is_import_statement && targets_python
}

fn is_python_file(path: &str) -> bool {
    FileCategory::from_path(Path::new(path)) == FileCategory::Source(Language::Python)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::{Annotations, FileId, Interner, ModuleSpecifier, RootRelativePath};
    use soll_graph::types::FileNode;

    #[derive(Clone, Copy)]
    struct TestEdge {
        from: &'static str,
        to: &'static str,
        kind: EdgeKind,
        is_type_only: bool,
        is_import_statement: bool,
    }

    fn import(from: &'static str, to: &'static str) -> TestEdge {
        TestEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            is_import_statement: true,
        }
    }

    fn file_id(interner: &mut Interner, path: &str) -> FileId {
        FileId::new(interner.intern(path))
    }

    fn cycles_of(edges: &[TestEdge]) -> Vec<Cycle> {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        for edge in edges {
            for path in [edge.from, edge.to] {
                graph.add_node(FileNode {
                    file_id: file_id(&mut interner, path),
                    path: RootRelativePath::new(path),
                    annotations: Annotations::new(),
                });
            }
            let raw_specifier = edge
                .is_import_statement
                .then(|| ModuleSpecifier::new(interner.intern(edge.to)));
            graph.add_edge(FileEdge {
                from: file_id(&mut interner, edge.from),
                to: file_id(&mut interner, edge.to),
                kind: edge.kind,
                is_type_only: edge.is_type_only,
                symbol_flow: None,
                raw_specifier,
            });
        }
        python_import_cycles(&graph)
    }

    fn cycle(files: &[&str]) -> Cycle {
        files.iter().map(|file| file.to_string()).collect()
    }

    #[test]
    fn import_statements_close_a_cycle() {
        let cycles = cycles_of(&[import("a.py", "b.py"), import("b.py", "a.py")]);

        assert_eq!(cycles, vec![cycle(&["a.py", "b.py"])]);
    }

    #[test]
    fn dynamic_import_closes_a_cycle() {
        let dynamic = TestEdge {
            kind: EdgeKind::Dynamic,
            ..import("b.py", "a.py")
        };

        let cycles = cycles_of(&[import("a.py", "b.py"), dynamic]);

        assert_eq!(cycles, vec![cycle(&["a.py", "b.py"])]);
    }

    #[test]
    fn type_only_edge_does_not_close_a_cycle() {
        let type_only = TestEdge {
            kind: EdgeKind::TypeOnly,
            is_type_only: true,
            ..import("b.py", "a.py")
        };

        let cycles = cycles_of(&[import("a.py", "b.py"), type_only]);

        assert!(cycles.is_empty());
    }

    #[test]
    fn edge_without_an_import_statement_does_not_close_a_cycle() {
        let structural = TestEdge {
            is_import_statement: false,
            ..import("b.py", "a.py")
        };

        let cycles = cycles_of(&[import("a.py", "b.py"), structural]);

        assert!(cycles.is_empty());
    }

    #[test]
    fn edge_through_a_file_that_is_not_python_does_not_close_a_cycle() {
        let cycles = cycles_of(&[import("a.py", "b.pyx"), import("b.pyx", "a.py")]);

        assert!(cycles.is_empty());
    }
}
