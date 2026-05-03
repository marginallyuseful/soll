//! Pipeline executor that chains specifier, graph, and enrichment reducers.
//!
//! The [`Pipeline`] collects reducers via a builder pattern and executes them
//! in a fixed order: specifier → graph → enrichment. This ordering ensures
//! that edges exist before graph transforms run, and that the graph structure
//! is stable before metadata is attached.

use std::collections::HashMap;
use std::time::Instant;

use rustc_hash::FxHashMap;

use super::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use super::types::{CacheScope, ReducerContext, SpecifierResolution};
use crate::reducer::builtins::resolve_utils::is_relative_specifier;
use crate::types::{EdgeKind, FileEdge};
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::symbol_flow::SymbolFlow;
use soll_core::FileId;
use soll_parser::types::ExportKind;

/// Tracks which reducer resolved each specifier during pipeline execution.
///
/// Built by [`Pipeline::execute_with_attribution`] to let the `diagnose`
/// command determine which provisions are needed by observing what each
/// reducer actually contributed. Each reducer that resolves at least one
/// specifier gets a win count and up to 3 example `(from_file, specifier)` pairs.
#[derive(Debug, Default)]
pub struct PipelineAttribution {
    /// Number of specifiers resolved by each reducer, keyed by reducer name.
    pub specifier_wins: HashMap<String, usize>,
    /// Up to 3 example `(from_file, specifier)` pairs per reducer.
    pub specifier_examples: HashMap<String, Vec<(String, String)>>,
}

impl PipelineAttribution {
    /// Creates an empty attribution tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a reducer win for the given specifier resolution.
    ///
    /// Increments the win count for `reducer_name` and stores up to 3
    /// example `(from_file, specifier)` pairs for diagnostic output.
    pub fn record(&mut self, reducer_name: &str, from_file: &str, specifier: &str) {
        *self
            .specifier_wins
            .entry(reducer_name.to_owned())
            .or_insert(0) += 1;
        let examples = self
            .specifier_examples
            .entry(reducer_name.to_owned())
            .or_default();
        if examples.len() < 3 {
            examples.push((from_file.to_owned(), specifier.to_owned()));
        }
    }
}

/// Per-reducer wall-clock timing for a single pipeline execution.
///
/// Returned by [`Pipeline::execute`] so callers can surface per-reducer
/// durations in the CLI timing envelope. Each `Vec` entry is `(name, ms)`.
#[derive(Default)]
pub struct PipelineTiming {
    /// Time spent building the import/re-export work lists before specifier resolution in milliseconds.
    pub work_build_ms: u64,
    /// Wall-clock time for the specifier resolution loop (resolution + edge creation) in milliseconds.
    pub resolve_loop_ms: u64,
    /// Per-reducer durations for specifier reducers, accumulated across all import resolutions.
    ///
    /// Each entry is `(reducer_name, total_ms)` where `total_ms` is summed across all
    /// specifiers tried against that reducer during the specifier phase.
    pub specifier_reducers: Vec<(String, u64)>,
    /// Per-reducer durations for graph reducers.
    pub graph_reducers: Vec<(String, u64)>,
    /// Per-reducer durations for enrichment reducers.
    pub enrichment_reducers: Vec<(String, u64)>,
    /// Resolution cache entries produced during this pipeline run.
    ///
    /// Each entry carries `(cache_key, resolution, reducer_name, scope)`.
    /// The caller uses these to persist the resolution cache across runs so
    /// subsequent invocations can skip the reducer chain for already-resolved
    /// specifiers. Entries whose winning reducer declares [`CacheScope::FileLocal`]
    /// are only valid for the importing file; [`CacheScope::Global`] entries are
    /// valid workspace-wide until any file changes.
    pub resolution_entries: Vec<(String, SpecifierResolution, String, CacheScope)>,
}

/// Composable pipeline of reducers that transforms a base [`ImportGraph`]
/// into a fully resolved, enriched graph.
///
/// Build with [`Pipeline::new`] and chain reducers via `add_*` methods.
/// Call [`execute`](Pipeline::execute) to run the full pipeline.
#[derive(Default)]
pub struct Pipeline {
    /// Specifier reducers tried in order for each unresolved import.
    specifier_reducers: Vec<Box<dyn SpecifierReducer>>,
    /// Graph-wide transforms applied after specifier resolution.
    graph_reducers: Vec<Box<dyn GraphReducer>>,
    /// Metadata enrichment applied after graph structure is final.
    enrichment_reducers: Vec<Box<dyn EnrichmentReducer>>,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("specifier_reducers", &self.specifier_reducers)
            .field("graph_reducers", &self.graph_reducers)
            .field("enrichment_reducers", &self.enrichment_reducers)
            .finish()
    }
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

    /// Add a pre-boxed specifier reducer to the pipeline.
    ///
    /// Used by [`compose_pipeline`] when adding reducers from a [`PluginReducers`].
    ///
    /// [`compose_pipeline`]: crate::compose::compose_pipeline
    /// [`PluginReducers`]: crate::compose::PluginReducers
    pub fn add_specifier_reducer_boxed(mut self, reducer: Box<dyn SpecifierReducer>) -> Self {
        self.specifier_reducers.push(reducer);
        self
    }

    /// Add a pre-boxed graph reducer to the pipeline.
    ///
    /// Used by [`compose_pipeline`] when adding reducers from a [`PluginReducers`].
    ///
    /// [`compose_pipeline`]: crate::compose::compose_pipeline
    /// [`PluginReducers`]: crate::compose::PluginReducers
    pub fn add_graph_reducer_boxed(mut self, reducer: Box<dyn GraphReducer>) -> Self {
        self.graph_reducers.push(reducer);
        self
    }

    /// Add a pre-boxed enrichment reducer to the pipeline.
    ///
    /// Used by [`compose_pipeline`] when adding reducers from a [`PluginReducers`].
    ///
    /// [`compose_pipeline`]: crate::compose::compose_pipeline
    /// [`PluginReducers`]: crate::compose::PluginReducers
    pub fn add_enrichment_reducer_boxed(mut self, reducer: Box<dyn EnrichmentReducer>) -> Self {
        self.enrichment_reducers.push(reducer);
        self
    }

    /// Resolve a single import specifier using the specifier reducer chain.
    ///
    /// Iterates the registered specifier reducers in order and returns the first
    /// non-[`SpecifierResolution::Skip`] result. Returns
    /// [`SpecifierResolution::Unresolved`] when no reducer claims the specifier.
    ///
    /// Suitable for single-file queries (e.g. `getFileFacts`) that need the
    /// resolution result for one specifier without running the full graph
    /// build machinery — graph reducers, enrichment reducers, work-list
    /// construction, and resolution-cache writes are all skipped.
    ///
    /// Internally delegates to the same inner reducer-walk loop used during
    /// full-pipeline execution, so any change to dispatch semantics applies
    /// consistently to both code paths.
    pub fn resolve_specifier_for_file(
        &self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let (result, _winner) = self.try_specifier_reducers(specifier, from_file, ctx, |_, _| {});
        match result {
            // The full-pipeline caller treats `Skip` as `Unresolved` (it
            // creates an `Unresolved` placeholder edge). Map here too so
            // callers don't have to know about the internal `Skip` sentinel.
            SpecifierResolution::Skip => SpecifierResolution::Unresolved,
            other => other,
        }
    }

    /// Returns an iterator over the names of all registered specifier reducers.
    ///
    /// Useful for tests and diagnostics that need to verify which reducers
    /// are included in the pipeline.
    pub fn specifier_reducer_names(&self) -> impl Iterator<Item = &str> {
        self.specifier_reducers.iter().map(|r| r.name())
    }

    /// Execute all reducers in order: specifier → graph → enrichment.
    ///
    /// **Specifier phase**: for each file in the facts map, for each import
    /// record, tries each specifier reducer in order. The first non-Skip
    /// result is used to create an edge in the graph. Per-reducer time is
    /// accumulated across all import resolutions using a `HashMap<name, Duration>`.
    ///
    /// **Graph phase**: each graph reducer transforms the graph in place.
    ///
    /// **Enrichment phase**: each enrichment reducer annotates the graph.
    ///
    /// Pass `pre_resolved` to seed the resolve loop with entries from a
    /// persistent cache. Cache hits skip the reducer chain entirely, keeping
    /// only the in-memory deduplication cache warm.
    ///
    /// Returns [`PipelineTiming`] with per-reducer wall-clock measurements and
    /// all resolution entries collected during this run.
    pub fn execute(
        &self,
        ctx: &mut ReducerContext<'_>,
        pre_resolved: Option<&FxHashMap<String, (SpecifierResolution, String)>>,
    ) -> PipelineTiming {
        self.execute_inner(ctx, None, pre_resolved)
    }

    /// Execute all reducers like [`execute`](Self::execute) but also track
    /// which reducer resolved each specifier into a [`PipelineAttribution`].
    ///
    /// The graph result is identical to `execute()`; the only difference is
    /// the additional attribution data returned alongside the timing.
    /// Pass `pre_resolved` to seed the resolve loop with persistent cache entries.
    pub fn execute_with_attribution(
        &self,
        ctx: &mut ReducerContext<'_>,
        pre_resolved: Option<&FxHashMap<String, (SpecifierResolution, String)>>,
    ) -> (PipelineTiming, PipelineAttribution) {
        let mut attribution = PipelineAttribution::new();
        let timing = self.execute_inner(ctx, Some(&mut attribution), pre_resolved);
        (timing, attribution)
    }

    /// Shared implementation for `execute` and `execute_with_attribution`.
    ///
    /// When `attribution` is `Some`, records which reducer won each specifier.
    /// When `pre_resolved` is `Some`, the resolve loop checks it before running
    /// the reducer chain, allowing persistent cache entries to short-circuit
    /// reducer execution.
    fn execute_inner(
        &self,
        ctx: &mut ReducerContext<'_>,
        mut attribution: Option<&mut PipelineAttribution>,
        pre_resolved: Option<&FxHashMap<String, (SpecifierResolution, String)>>,
    ) -> PipelineTiming {
        // Phase 1: Resolve specifiers and create edges.
        //
        // Build the import work list from file-level imports in the facts map,
        // then append re-export work items.
        let work_build_start = Instant::now();

        // Collect file-level imports from all facts.
        let import_work: Vec<_> = ctx
            .facts
            .iter()
            .flat_map(|(_fid, fact)| {
                let from_file_id = fact.file_id;
                let from_path = std::path::PathBuf::from(fact.path.as_str());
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
                            imp.span,
                            imp.is_dynamic,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        let reexport_work: Vec<_> = ctx
            .facts
            .iter()
            .flat_map(|(_fid, fact)| {
                let from_file_id = fact.file_id;
                let from_path = std::path::PathBuf::from(fact.path.as_str());
                fact.parsed
                    .exports
                    .iter()
                    .filter_map(move |exp| match &exp.kind {
                        ExportKind::ReExportNamed { source } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            exp.names.iter().map(|n| n.exported).collect::<Vec<_>>(),
                            exp.span,
                            false,
                        )),
                        ExportKind::ReExportWildcard { source } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            vec![],
                            exp.span,
                            false,
                        )),
                        ExportKind::ReExportNamespace { source, namespace } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            vec![*namespace],
                            exp.span,
                            false,
                        )),
                        ExportKind::Named | ExportKind::Default => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        let import_work: Vec<_> = import_work.into_iter().chain(reexport_work).collect();

        let resolved_work: Vec<_> = import_work
            .into_iter()
            .map(
                |(from_id, from_path, spec_id, is_type_only, symbols, span, is_dynamic)| {
                    let specifier_str = spec_id.resolve(ctx.interner).to_owned();
                    (
                        from_id,
                        from_path,
                        specifier_str,
                        is_type_only,
                        symbols,
                        span,
                        is_dynamic,
                    )
                },
            )
            .collect();

        let work_build_ns = work_build_start.elapsed().as_nanos();

        let mut spec_timing_ns: HashMap<&str, u128> = self
            .specifier_reducers
            .iter()
            .map(|r| (r.name(), 0u128))
            .collect();

        let mut resolution_cache: FxHashMap<String, SpecifierResolution> =
            FxHashMap::with_capacity_and_hasher(resolved_work.len(), Default::default());
        let mut key_buf = String::with_capacity(256);

        // Also cache the winning reducer name per cache key, for attribution.
        let mut winner_cache: FxHashMap<String, Option<String>> =
            FxHashMap::with_capacity_and_hasher(resolved_work.len(), Default::default());

        let resolve_loop_start = Instant::now();
        for (from_file_id, from_path, specifier, is_type_only, symbols, span, is_dynamic) in
            resolved_work
        {
            let from_str = from_path.to_str().unwrap_or("");
            let dir_end = from_str.rfind('/').unwrap_or(0);
            key_buf.clear();
            key_buf.push_str(&from_str[..dir_end]);
            key_buf.push('\0');
            key_buf.push_str(&specifier);

            let (resolution, winner_name) =
                if let Some(cached) = resolution_cache.get(key_buf.as_str()) {
                    // In-memory deduplication hit — reuse result from this run.
                    let winner = winner_cache.get(key_buf.as_str()).cloned().unwrap_or(None);
                    (cached.clone(), winner)
                } else if let Some(pre) = pre_resolved.and_then(|p| p.get(key_buf.as_str())) {
                    // Persistent cache hit — skip reducer chain entirely.
                    resolution_cache.insert(key_buf.clone(), pre.0.clone());
                    winner_cache.insert(key_buf.clone(), Some(pre.1.clone()));
                    (pre.0.clone(), Some(pre.1.clone()))
                } else {
                    // Cache miss — run reducer chain.
                    let (result, winner) = self.resolve_specifier_timed_with_winner(
                        &specifier,
                        &from_path,
                        ctx,
                        &mut spec_timing_ns,
                    );
                    resolution_cache.insert(key_buf.clone(), result.clone());
                    winner_cache.insert(key_buf.clone(), winner.clone());
                    (result, winner)
                };

            // Record attribution if tracking.
            if let Some(ref mut attr) = attribution {
                if let Some(winner_name) = &winner_name {
                    attr.record(winner_name, from_str, &specifier);
                }
            }

            let symbol_flow = if symbols.is_empty() {
                None
            } else {
                Some(SymbolFlow::named(symbols))
            };

            match resolution {
                SpecifierResolution::Resolved { file_id, .. } => {
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: file_id,
                        is_type_only,
                        kind: if is_dynamic {
                            EdgeKind::Dynamic
                        } else {
                            EdgeKind::Resolved
                        },
                        symbol_flow,
                    });
                }
                SpecifierResolution::External { package_name } => {
                    ctx.graph
                        .add_file_to_external_edge(from_file_id, &package_name);
                }
                SpecifierResolution::Unresolved | SpecifierResolution::Skip => {
                    let placeholder_id = FileId::new(ctx.interner.intern(&specifier));
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: placeholder_id,
                        is_type_only,
                        kind: EdgeKind::Unresolved,
                        symbol_flow,
                    });

                    if let Some(config) = ctx.config {
                        if is_relative_specifier(&specifier) && !config.resolve.file_relative {
                            let mut diag = Diagnostic::new(
                                ErrorCode::ProvisionAvailable,
                                format!(
                                    "unresolved relative specifier '{}' — enable file-relative resolution to resolve this import",
                                    specifier
                                ),
                            )
                            .with_file(from_path.to_string_lossy().into_owned())
                            .with_span(span)
                            .with_help(
                                "set `resolve.file-relative = true` in soll.toml"
                                    .to_string(),
                            );

                            // Compute 1-based line/column from byte offset if the
                            // source is still readable (OS page cache makes this cheap).
                            if let Ok(source) = ctx.vfs.read_to_string(&ctx.root.join(&from_path)) {
                                diag = diag.with_location(span.start_line_column(&source));
                            }

                            ctx.diagnostics.push(diag);
                        }
                    }
                }
            }
        }

        let resolve_loop_ns = resolve_loop_start.elapsed().as_nanos();

        // Build resolution_entries: collect all entries from this run with their scope.
        // Only entries resolved by the reducer chain (not pre-populated hits) appear here,
        // but entries that were in-memory-deduplicated within this run are also included.
        // The winner_cache is the authoritative source of which reducer won each key.
        let resolution_entries: Vec<(String, SpecifierResolution, String, CacheScope)> =
            resolution_cache
                .into_iter()
                .filter_map(|(key, resolution)| {
                    let winner = winner_cache.get(&key)?.as_ref()?;
                    let scope = self
                        .specifier_reducers
                        .iter()
                        .find(|r| r.name() == winner)
                        .map(|r| r.cache_scope())
                        .unwrap_or(CacheScope::Global);
                    Some((key, resolution, winner.clone(), scope))
                })
                .collect();

        let specifier_reducers: Vec<(String, u64)> = self
            .specifier_reducers
            .iter()
            .map(|r| {
                let ns = spec_timing_ns.get(r.name()).copied().unwrap_or(0);
                (r.name().to_owned(), (ns / 1_000_000) as u64)
            })
            .collect();

        let mut graph_reducers: Vec<(String, u64)> = Vec::with_capacity(self.graph_reducers.len());
        for reducer in &self.graph_reducers {
            let start = Instant::now();
            reducer.reduce(ctx);
            let ms = start.elapsed().as_millis() as u64;
            graph_reducers.push((reducer.name().to_owned(), ms));
        }

        let mut enrichment_reducers: Vec<(String, u64)> =
            Vec::with_capacity(self.enrichment_reducers.len());
        for reducer in &self.enrichment_reducers {
            let start = Instant::now();
            reducer.enrich(ctx);
            let ms = start.elapsed().as_millis() as u64;
            enrichment_reducers.push((reducer.name().to_owned(), ms));
        }

        PipelineTiming {
            work_build_ms: (work_build_ns / 1_000_000) as u64,
            resolve_loop_ms: (resolve_loop_ns / 1_000_000) as u64,
            specifier_reducers,
            graph_reducers,
            enrichment_reducers,
            resolution_entries,
        }
    }

    /// Try each specifier reducer in order, returning the result and the
    /// name of the winning reducer (if any).
    ///
    /// Accumulates nanoseconds per reducer into `timing_ns`. When attribution
    /// is active, the caller uses the winner name to record which reducer
    /// resolved each specifier. Thin adapter over [`try_specifier_reducers`]
    /// that converts the borrowed winner name to an owned `String` for the
    /// attribution map.
    ///
    /// [`try_specifier_reducers`]: Self::try_specifier_reducers
    fn resolve_specifier_timed_with_winner<'a>(
        &'a self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
        timing_ns: &mut HashMap<&'a str, u128>,
    ) -> (SpecifierResolution, Option<String>) {
        let (result, winner) =
            self.try_specifier_reducers(specifier, from_file, ctx, |name, elapsed_ns| {
                *timing_ns.entry(name).or_insert(0) += elapsed_ns;
            });
        (result, winner.map(|n| n.to_owned()))
    }

    /// Walk the specifier reducer chain in order and return the first
    /// non-[`SpecifierResolution::Skip`] result, plus the name of the
    /// winning reducer (if any).
    ///
    /// `on_reducer` is invoked once per reducer attempt with the reducer
    /// name and elapsed nanoseconds — the timed caller threads that through
    /// to its per-reducer timing map; cheap callers pass a no-op closure
    /// (the optimiser erases it).
    ///
    /// Single source of truth for "how do specifier reducers dispatch":
    /// any change to iteration order, early-exit semantics, or `Skip`
    /// handling lives here, not duplicated across call sites.
    fn try_specifier_reducers<'a>(
        &'a self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
        mut on_reducer: impl FnMut(&'a str, u128),
    ) -> (SpecifierResolution, Option<&'a str>) {
        for reducer in &self.specifier_reducers {
            let start = Instant::now();
            let result = reducer.resolve_specifier(specifier, from_file, ctx);
            let elapsed_ns = start.elapsed().as_nanos();
            on_reducer(reducer.name(), elapsed_ns);
            if result != SpecifierResolution::Skip {
                return (result, Some(reducer.name()));
            }
        }
        (SpecifierResolution::Skip, None)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use soll_core::vfs::MemoryFs;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner};
    use soll_facts::types::FactsMap;

    use crate::reducer::cache::ReducerCache;
    use crate::types::ImportGraph;

    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn make_ctx<'a>(
        graph: &'a mut ImportGraph,
        facts: &'a FactsMap,
        interner: &'a mut Interner,
        diagnostics: &'a mut DiagnosticBag,
        topology: &'a WorkspaceTopology,
        reducer_cache: &'a mut ReducerCache,
        vfs: &'a MemoryFs,
        root: &'a Path,
    ) -> ReducerContext<'a> {
        ReducerContext {
            graph,
            facts,
            interner,
            vfs,
            root,
            diagnostics,
            topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache,
        }
    }

    #[test]
    fn empty_pipeline_returns_unresolved_for_any_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::new();
        let mut interner = Interner::default();
        let mut diagnostics = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let mut reducer_cache = ReducerCache::new();
        let vfs = MemoryFs::new();
        let root = Path::new("project");

        let pipeline = Pipeline::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &mut diagnostics,
            &topology,
            &mut reducer_cache,
            &vfs,
            root,
        );

        let result =
            pipeline.resolve_specifier_for_file("./foo", Path::new("project/index.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Unresolved);
    }
}
