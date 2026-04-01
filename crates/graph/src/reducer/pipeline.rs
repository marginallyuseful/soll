//! Pipeline executor that chains specifier, graph, and enrichment reducers.
//!
//! The [`Pipeline`] collects reducers via a builder pattern and executes them
//! in a fixed order: specifier → graph → enrichment. This ordering ensures
//! that edges exist before graph transforms run, and that the graph structure
//! is stable before metadata is attached.

use super::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use super::types::{ReducerContext, SpecifierResolution};
use crate::types::{EdgeKind, FileEdge};
use filescope_core::FileId;

/// Composable pipeline of reducers that transforms a base [`ImportGraph`]
/// into a fully resolved, enriched graph.
///
/// Build with [`Pipeline::new`] and chain reducers via `add_*` methods.
/// Call [`execute`](Pipeline::execute) to run the full pipeline.
#[derive(Debug, Default)]
pub struct Pipeline {
    /// Specifier reducers tried in order for each unresolved import.
    specifier_reducers: Vec<Box<dyn SpecifierReducer>>,
    /// Graph-wide transforms applied after specifier resolution.
    graph_reducers: Vec<Box<dyn GraphReducer>>,
    /// Metadata enrichment applied after graph structure is final.
    enrichment_reducers: Vec<Box<dyn EnrichmentReducer>>,
}

impl Pipeline {
    /// Create an empty pipeline with no reducers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a specifier reducer to the pipeline.
    ///
    /// Specifier reducers are tried in insertion order for each import specifier.
    /// The first non-[`SpecifierResolution::Skip`] result wins.
    pub fn add_specifier_reducer(mut self, reducer: impl SpecifierReducer + 'static) -> Self {
        self.specifier_reducers.push(Box::new(reducer));
        self
    }

    /// Add a graph reducer to the pipeline.
    ///
    /// Graph reducers run after all specifier resolution, in insertion order.
    pub fn add_graph_reducer(mut self, reducer: impl GraphReducer + 'static) -> Self {
        self.graph_reducers.push(Box::new(reducer));
        self
    }

    /// Add an enrichment reducer to the pipeline.
    ///
    /// Enrichment reducers run last, in insertion order.
    pub fn add_enrichment_reducer(mut self, reducer: impl EnrichmentReducer + 'static) -> Self {
        self.enrichment_reducers.push(Box::new(reducer));
        self
    }

    /// Execute all reducers in order: specifier → graph → enrichment.
    ///
    /// **Specifier phase**: for each file in the facts map, for each import
    /// record, tries each specifier reducer in order. The first non-Skip
    /// result is used to create an edge in the graph.
    ///
    /// **Graph phase**: each graph reducer transforms the graph in place.
    ///
    /// **Enrichment phase**: each enrichment reducer annotates the graph.
    pub fn execute(&self, ctx: &mut ReducerContext<'_>) {
        // Phase 1: Resolve specifiers and create edges.
        // Collect import records first to avoid borrow conflicts.
        // We need interner to resolve specifier strings, so collect specifier IDs
        // and resolve them in a separate pass.
        let root = ctx.root.to_path_buf();
        let import_work: Vec<_> = ctx
            .facts
            .iter()
            .flat_map(|(_fid, fact)| {
                let from_file_id = fact.file_id;
                let from_path = fact.path.to_path(&root);
                fact.parsed
                    .imports
                    .iter()
                    .map(move |imp| {
                        (
                            from_file_id,
                            from_path.clone(),
                            imp.specifier,
                            imp.is_type_only,
                            imp.names.iter().map(|n| n.local).collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        // Resolve specifier IDs to strings using the interner.
        let resolved_work: Vec<_> = import_work
            .into_iter()
            .map(|(from_id, from_path, spec_id, is_type_only, symbols)| {
                let specifier_str = spec_id.resolve(ctx.interner).to_owned();
                (from_id, from_path, specifier_str, is_type_only, symbols)
            })
            .collect();

        for (from_file_id, from_path, specifier, is_type_only, symbols) in resolved_work {
            let resolution = self.resolve_specifier(&specifier, &from_path, ctx);
            match resolution {
                SpecifierResolution::Resolved { file_id, .. } => {
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: file_id,
                        symbols,
                        is_type_only,
                        kind: EdgeKind::Resolved,
                    });
                }
                SpecifierResolution::External { package_name } => {
                    ctx.graph
                        .add_file_to_external_edge(from_file_id, &package_name);
                }
                SpecifierResolution::Unresolved => {
                    // Create a placeholder node for unresolved specifiers
                    let placeholder_id = FileId::new(ctx.interner.intern(&specifier));
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: placeholder_id,
                        symbols,
                        is_type_only,
                        kind: EdgeKind::Unresolved,
                    });
                }
                SpecifierResolution::Skip => {
                    // No reducer handled it — treat as unresolved
                    let placeholder_id = FileId::new(ctx.interner.intern(&specifier));
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: placeholder_id,
                        symbols,
                        is_type_only,
                        kind: EdgeKind::Unresolved,
                    });
                }
            }
        }

        // Phase 2: Graph transforms.
        for reducer in &self.graph_reducers {
            reducer.reduce(ctx);
        }

        // Phase 3: Enrichment.
        for reducer in &self.enrichment_reducers {
            reducer.enrich(ctx);
        }
    }

    /// Try each specifier reducer in order; return the first non-Skip result.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        for reducer in &self.specifier_reducers {
            let result = reducer.resolve_specifier(specifier, from_file, ctx);
            if result != SpecifierResolution::Skip {
                return result;
            }
        }
        SpecifierResolution::Skip
    }
}
