//! Pipeline executor that chains specifier, graph, and enrichment reducers.
//!
//! The [`Pipeline`] collects reducers via a builder pattern and executes them
//! in a fixed order: specifier → graph → enrichment. This ordering ensures
//! that edges exist before graph transforms run, and that the graph structure
//! is stable before metadata is attached.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::FxHashMap;

use super::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use super::types::{ReducerContext, SpecifierResolution};
use crate::types::{EdgeKind, FileEdge};
use filescope_core::FileId;
use filescope_parser::types::ExportKind;
use filescope_store::traits::FactsCache;
use filescope_store::types::{CachedResolution, ResolutionCacheKey};

/// Per-reducer wall-clock timing for a single pipeline execution.
///
/// Returned by [`Pipeline::execute`] so callers can surface per-reducer
/// durations in the CLI timing envelope. Each `Vec` entry is `(name, ms)`.
pub struct PipelineTiming {
    /// Per-reducer durations for specifier reducers, accumulated across all import resolutions.
    ///
    /// Each entry is `(reducer_name, total_ms)` where `total_ms` is summed across all
    /// specifiers tried against that reducer during the specifier phase.
    pub specifier_reducers: Vec<(String, u64)>,
    /// Per-reducer durations for graph reducers.
    pub graph_reducers: Vec<(String, u64)>,
    /// Per-reducer durations for enrichment reducers.
    pub enrichment_reducers: Vec<(String, u64)>,
}

/// Composable pipeline of reducers that transforms a base [`ImportGraph`]
/// into a fully resolved, enriched graph.
///
/// Build with [`Pipeline::new`] and chain reducers via `add_*` methods.
/// Call [`execute`](Pipeline::execute) to run the full pipeline.
///
/// When constructed with an optional `Arc<dyn FactsCache>`, the pipeline
/// performs cross-run resolution caching: on in-run cache miss, it checks the
/// cross-run cache per-reducer before calling the reducer.
#[derive(Default)]
pub struct Pipeline {
    /// Specifier reducers tried in order for each unresolved import.
    specifier_reducers: Vec<Box<dyn SpecifierReducer>>,
    /// Graph-wide transforms applied after specifier resolution.
    graph_reducers: Vec<Box<dyn GraphReducer>>,
    /// Metadata enrichment applied after graph structure is final.
    enrichment_reducers: Vec<Box<dyn EnrichmentReducer>>,
    /// Optional cross-run resolution cache for skipping reducer calls.
    cross_run_cache: Option<Arc<dyn FactsCache>>,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("specifier_reducers", &self.specifier_reducers)
            .field("graph_reducers", &self.graph_reducers)
            .field("enrichment_reducers", &self.enrichment_reducers)
            .field(
                "cross_run_cache",
                &self.cross_run_cache.as_ref().map(|_| "Some(...)"),
            )
            .finish()
    }
}

impl Pipeline {
    /// Create an empty pipeline with no reducers and no cross-run cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a pipeline with an optional cross-run resolution cache.
    ///
    /// When `cache` is `Some`, the pipeline checks it for cached resolution
    /// results before calling specifier reducers. When `None`, this is
    /// equivalent to [`Pipeline::new`].
    pub fn with_cache(cache: Option<Arc<dyn FactsCache>>) -> Self {
        Self {
            cross_run_cache: cache,
            ..Self::default()
        }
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
    /// result is used to create an edge in the graph. Per-reducer time is
    /// accumulated across all import resolutions using a `HashMap<name, Duration>`.
    ///
    /// **Graph phase**: each graph reducer transforms the graph in place.
    ///
    /// **Enrichment phase**: each enrichment reducer annotates the graph.
    ///
    /// Returns [`PipelineTiming`] with per-reducer wall-clock measurements.
    pub fn execute(&self, ctx: &mut ReducerContext<'_>) -> PipelineTiming {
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

        // Re-export pass: collect work items for re-export statements.
        //
        // Re-export statements (`export { a } from './a'`, `export * from './a'`,
        // `export * as A from './a'`) carry a source specifier just like imports.
        // They are appended to the same work vec so they flow through the
        // identical resolution loop — no special-casing required.
        let reexport_work: Vec<_> = ctx
            .facts
            .iter()
            .flat_map(|(_fid, fact)| {
                let from_file_id = fact.file_id;
                let from_path = fact.path.to_path(&root);
                fact.parsed
                    .exports
                    .iter()
                    .filter_map(move |exp| match &exp.kind {
                        ExportKind::ReExportNamed { source } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            exp.names.iter().map(|n| n.local).collect::<Vec<_>>(),
                        )),
                        ExportKind::ReExportWildcard { source } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            vec![],
                        )),
                        ExportKind::ReExportNamespace { source, namespace } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            vec![*namespace],
                        )),
                        ExportKind::Named | ExportKind::Default => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        let import_work: Vec<_> = import_work.into_iter().chain(reexport_work).collect();

        // Resolve specifier IDs to strings using the interner.
        let resolved_work: Vec<_> = import_work
            .into_iter()
            .map(|(from_id, from_path, spec_id, is_type_only, symbols)| {
                let specifier_str = spec_id.resolve(ctx.interner).to_owned();
                (from_id, from_path, specifier_str, is_type_only, symbols)
            })
            .collect();

        // Accumulate per-reducer time across all specifier resolutions.
        // HashMap key is reducer name; value is accumulated nanoseconds.
        let mut spec_timing_ns: HashMap<&str, u128> = self
            .specifier_reducers
            .iter()
            .map(|r| (r.name(), 0u128))
            .collect();

        // Per-(dir, specifier) resolution cache so that duplicate imports from
        // the same directory (e.g. two files both importing `./utils`) go through
        // the reducer chain only once. The cache key is `"dir\0specifier"` — a single
        // concatenated string using NUL as separator (cannot appear in paths).
        // A reusable `key_buf` avoids allocation on cache hits: we build the key
        // in-place and only clone into the map on a cache miss.
        let mut resolution_cache: FxHashMap<String, SpecifierResolution> =
            FxHashMap::with_capacity_and_hasher(resolved_work.len(), Default::default());
        let mut key_buf = String::with_capacity(256);

        for (from_file_id, from_path, specifier, is_type_only, symbols) in resolved_work {
            // Build cache key in reusable buffer — zero allocation on cache hit.
            let from_str = from_path.to_str().unwrap_or("");
            let dir_end = from_str.rfind(std::path::MAIN_SEPARATOR).unwrap_or(0);
            key_buf.clear();
            key_buf.push_str(&from_str[..dir_end]);
            key_buf.push('\0');
            key_buf.push_str(&specifier);

            let resolution = if let Some(cached) = resolution_cache.get(key_buf.as_str()) {
                // In-run cache hit — clone the cached result and attribute 0ns timing.
                cached.clone()
            } else {
                // In-run cache miss — try cross-run cache, then fall back to reducers.
                let result = self.resolve_with_cross_run_cache(
                    &specifier,
                    &from_str[..dir_end],
                    &from_path,
                    ctx,
                    &mut spec_timing_ns,
                );
                resolution_cache.insert(key_buf.clone(), result.clone());
                result
            };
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

        // Convert accumulated specifier timing to the output format.
        let specifier_reducers: Vec<(String, u64)> = self
            .specifier_reducers
            .iter()
            .map(|r| {
                let ns = spec_timing_ns.get(r.name()).copied().unwrap_or(0);
                (r.name().to_owned(), (ns / 1_000_000) as u64)
            })
            .collect();

        // Phase 2: Graph transforms — time each reducer individually.
        let mut graph_reducers: Vec<(String, u64)> = Vec::with_capacity(self.graph_reducers.len());
        for reducer in &self.graph_reducers {
            let start = Instant::now();
            reducer.reduce(ctx);
            let ms = start.elapsed().as_millis() as u64;
            graph_reducers.push((reducer.name().to_owned(), ms));
        }

        // Phase 3: Enrichment — time each reducer individually.
        let mut enrichment_reducers: Vec<(String, u64)> =
            Vec::with_capacity(self.enrichment_reducers.len());
        for reducer in &self.enrichment_reducers {
            let start = Instant::now();
            reducer.enrich(ctx);
            let ms = start.elapsed().as_millis() as u64;
            enrichment_reducers.push((reducer.name().to_owned(), ms));
        }

        PipelineTiming {
            specifier_reducers,
            graph_reducers,
            enrichment_reducers,
        }
    }

    /// Try resolving via the cross-run cache first, then fall back to reducers.
    ///
    /// For each reducer, builds a `ResolutionCacheKey` and checks the cross-run
    /// cache. On hit with `Resolved { path }`, validates the path exists in the
    /// file_set. On stale path or miss, delegates to the reducer and caches
    /// the result.
    fn resolve_with_cross_run_cache<'a>(
        &'a self,
        specifier: &str,
        from_dir: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
        timing_ns: &mut HashMap<&'a str, u128>,
    ) -> SpecifierResolution {
        if let Some(cache) = &self.cross_run_cache {
            for reducer in &self.specifier_reducers {
                let fingerprint = reducer.context_fingerprint(ctx);
                let cache_key = ResolutionCacheKey {
                    reducer_name: reducer.name().to_string(),
                    specifier: specifier.to_string(),
                    from_dir: from_dir.to_string(),
                    context_fingerprint: fingerprint,
                };

                if let Some(cached) = cache.get_resolution(&cache_key) {
                    // Validate hit: for Resolved paths, check the target still exists.
                    match &cached {
                        CachedResolution::Resolved { path } => {
                            let exists = if let Some(file_set) = ctx.file_set {
                                file_set.contains(path.as_str())
                            } else {
                                ctx.vfs.is_file(std::path::Path::new(path))
                            };
                            if exists {
                                // Valid cache hit — convert to SpecifierResolution.
                                let file_id = FileId::new(ctx.interner.intern(path));
                                return SpecifierResolution::Resolved { file_id };
                            }
                            // Stale — fall through to reducer below.
                        }
                        CachedResolution::External { package_name } => {
                            return SpecifierResolution::External {
                                package_name: package_name.clone(),
                            };
                        }
                        CachedResolution::Unresolved => {
                            return SpecifierResolution::Unresolved;
                        }
                        CachedResolution::Skip => {
                            // This reducer skipped — try next reducer.
                            continue;
                        }
                    }
                }

                // Cross-run cache miss — call the reducer.
                let start = Instant::now();
                let result = reducer.resolve_specifier(specifier, from_file, ctx);
                let elapsed_ns = start.elapsed().as_nanos();
                *timing_ns.entry(reducer.name()).or_insert(0) += elapsed_ns;

                // Cache the result.
                let cached_resolution = match &result {
                    SpecifierResolution::Resolved { file_id } => {
                        let path = file_id.resolve(ctx.interner).to_string();
                        CachedResolution::Resolved { path }
                    }
                    SpecifierResolution::External { package_name } => CachedResolution::External {
                        package_name: package_name.clone(),
                    },
                    SpecifierResolution::Unresolved => CachedResolution::Unresolved,
                    SpecifierResolution::Skip => CachedResolution::Skip,
                };
                cache.put_resolution(&cache_key, &cached_resolution);

                if result != SpecifierResolution::Skip {
                    return result;
                }
            }
            SpecifierResolution::Skip
        } else {
            // No cross-run cache — delegate directly to reducers.
            self.resolve_specifier_timed(specifier, from_file, ctx, timing_ns)
        }
    }

    /// Try each specifier reducer in order, accumulating time per reducer.
    ///
    /// Measures nanoseconds spent in each reducer and adds them to `timing_ns`
    /// keyed by the reducer's name. Returns the first non-Skip result.
    fn resolve_specifier_timed<'a>(
        &'a self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
        timing_ns: &mut HashMap<&'a str, u128>,
    ) -> SpecifierResolution {
        for reducer in &self.specifier_reducers {
            let start = Instant::now();
            let result = reducer.resolve_specifier(specifier, from_file, ctx);
            let elapsed_ns = start.elapsed().as_nanos();
            *timing_ns.entry(reducer.name()).or_insert(0) += elapsed_ns;
            if result != SpecifierResolution::Skip {
                return result;
            }
        }
        SpecifierResolution::Skip
    }
}
