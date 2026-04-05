//! Cycle detection in the import graph.
//!
//! Detects circular dependencies and reports the full cycle path so that
//! users can identify and break the cycle. Uses Tarjan's strongly connected
//! components algorithm — each SCC with more than one node (or a self-loop)
//! is reported as a cycle.

use std::collections::HashMap;

use filescope_core::{Diagnostic, ErrorCode, FileId, Interner};

use crate::types::ImportGraph;

/// A single cycle in the import graph, represented as an ordered path
/// of file ids forming the cycle.
///
/// For a cycle A → B → C → A, the path is `[A, B, C]`.
/// For a self-loop A → A, the path is `[A]`.
#[derive(Debug, Clone)]
pub struct Cycle {
    /// The ordered sequence of file ids forming this cycle.
    pub path: Vec<FileId>,
}

/// Detects all cycles in the import graph using Tarjan's SCC algorithm.
///
/// Returns one [`Cycle`] per strongly connected component that contains
/// more than one node or a self-loop. Acyclic graphs return an empty vec.
pub fn detect_cycles(graph: &ImportGraph) -> Vec<Cycle> {
    let mut state = TarjanState {
        index_counter: 0,
        stack: Vec::new(),
        on_stack: HashMap::new(),
        indices: HashMap::new(),
        lowlinks: HashMap::new(),
        sccs: Vec::new(),
    };

    for node in graph.nodes() {
        if !state.indices.contains_key(&node.file_id) {
            strongconnect(graph, node.file_id, &mut state);
        }
    }

    // Filter SCCs: keep only those with >1 node, or a single node with a self-loop.
    state
        .sccs
        .into_iter()
        .filter(|scc| {
            if scc.len() > 1 {
                return true;
            }
            if scc.len() == 1 {
                let id = scc[0];
                return graph.imports(id).iter().any(|e| e.to == id);
            }
            false
        })
        .map(|scc| Cycle { path: scc })
        .collect()
}

/// Converts detected cycles into [`Diagnostic`]s for user-facing reporting.
///
/// Each cycle produces one diagnostic with error code [`CycleDetected`](ErrorCode::CycleDetected)
/// and a message showing the full cycle path with file names.
pub fn cycles_to_diagnostics(cycles: &[Cycle], interner: &Interner) -> Vec<Diagnostic> {
    cycles
        .iter()
        .map(|cycle| {
            let path_str: Vec<&str> = cycle.path.iter().map(|id| id.resolve(interner)).collect();
            let cycle_display = format!("{} → {}", path_str.join(" → "), path_str[0]);
            Diagnostic::new(
                ErrorCode::CycleDetected,
                format!("circular dependency detected: {}", cycle_display),
            )
        })
        .collect()
}

/// Internal state for Tarjan's SCC algorithm.
struct TarjanState {
    index_counter: u32,
    stack: Vec<FileId>,
    on_stack: HashMap<FileId, bool>,
    indices: HashMap<FileId, u32>,
    lowlinks: HashMap<FileId, u32>,
    sccs: Vec<Vec<FileId>>,
}

/// Recursive Tarjan strongconnect procedure.
fn strongconnect(graph: &ImportGraph, v: FileId, state: &mut TarjanState) {
    state.indices.insert(v, state.index_counter);
    state.lowlinks.insert(v, state.index_counter);
    state.index_counter += 1;
    state.stack.push(v);
    state.on_stack.insert(v, true);

    for edge in graph.imports(v) {
        let w = edge.to;
        if !state.indices.contains_key(&w) {
            strongconnect(graph, w, state);
            let w_low = state.lowlinks[&w];
            let v_low = state
                .lowlinks
                .get_mut(&v)
                .expect("Tarjan invariant: v in lowlinks after insertion");
            if w_low < *v_low {
                *v_low = w_low;
            }
        } else if state.on_stack.get(&w).copied().unwrap_or(false) {
            let w_idx = state.indices[&w];
            let v_low = state
                .lowlinks
                .get_mut(&v)
                .expect("Tarjan invariant: v in lowlinks after strongconnect");
            if w_idx < *v_low {
                *v_low = w_idx;
            }
        }
    }

    if state.lowlinks[&v] == state.indices[&v] {
        let mut scc = Vec::new();
        loop {
            let w = state
                .stack
                .pop()
                .expect("Tarjan invariant: stack non-empty during SCC assembly");
            state.on_stack.insert(w, false);
            scc.push(w);
            if w == v {
                break;
            }
        }
        scc.reverse();
        state.sccs.push(scc);
    }
}
