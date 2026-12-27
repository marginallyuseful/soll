//! Pipeline executor that chains specifier, graph, and enrichment reducers.
//!
//! The [`Pipeline`] collects reducers via a builder pattern and executes them
//! in a fixed order: specifier → graph → enrichment. This ordering ensures
//! that edges exist before graph transforms run, and that the graph structure
//! is stable before metadata is attached.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rustc_hash::FxHashMap;

use super::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use super::types::{CacheScope, ReducerContext, SpecifierResolution};
use crate::reducer::builtins::barrel_classifier::mixes_local_exports_and_reexports;
use crate::reducer::builtins::gha::is_run_script_specifier;
use crate::reducer::builtins::resolve_utils::{
    bare_package_name, is_relative_specifier, resolve_relative_base,
};
use crate::reducer::builtins::root_dirs::root_target_of_dot_specifier;
use crate::types::{EdgeKind, FileEdge};
use soll_core::category::{FileCategory, Language};
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::gha::{
    node_extension_candidates, node_index_candidates, node_main_candidates, node_main_field,
    GHA_RUN_NAMED, GHA_RUN_NODE, GHA_RUN_TOKENS, GHA_RUN_UNKNOWN_DIRECTORY,
};
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, SymbolId, Vfs, WorkspaceTopology};
use soll_parser::types::{ExportKind, ImportRecord};
use soll_resolver::import_trace::{ImportSite, UnresolvedImport, UnresolvedReason};

fn unresolved_reason(specifier: &str, topology: &WorkspaceTopology) -> Option<UnresolvedReason> {
    if is_relative_specifier(specifier) {
        return Some(UnresolvedReason::RelativeTargetMissing);
    }
    let package = topology
        .find_by_name(bare_package_name(specifier))?
        .name
        .clone();
    Some(if specifier == package {
        UnresolvedReason::WorkspaceEntryMissing { package }
    } else {
        UnresolvedReason::WorkspaceSubpathMissing { package }
    })
}

fn is_stylesheet(from_file: &Path) -> bool {
    from_file
        .extension()
        .is_some_and(|extension| extension == "css")
}

fn is_stylesheet_package_import(from_file: &Path, specifier: &str) -> bool {
    is_stylesheet(from_file) && !is_relative_specifier(specifier)
}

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

pub const RUN_FILE_MISSING: &str = "a run step names a file that does not exist:";
pub const RUN_DIRECTORY_UNKNOWN: &str =
    "a run step has a working directory that is not known, so the files it names are not read:";

struct RunMarks {
    tokens: rustc_hash::FxHashSet<String>,
    named: rustc_hash::FxHashSet<String>,
    node: rustc_hash::FxHashSet<String>,
    unknown_directory: rustc_hash::FxHashMap<String, Vec<(String, String)>>,
}

fn unknown_directories(
    entries: Vec<String>,
) -> rustc_hash::FxHashMap<String, Vec<(String, String)>> {
    let mut by_specifier: rustc_hash::FxHashMap<String, Vec<(String, String)>> =
        rustc_hash::FxHashMap::default();
    for entry in entries {
        let parts: Vec<&str> = entry.split('\u{1f}').collect();
        if let [job, index, directory, specifier] = parts[..] {
            by_specifier
                .entry(specifier.to_owned())
                .or_default()
                .push((format!("{job}\u{1f}{index}"), directory.to_owned()));
        }
    }
    by_specifier
}

impl RunMarks {
    fn of(annotations: &soll_core::Annotations) -> Self {
        Self {
            tokens: annotations
                .get(&GHA_RUN_TOKENS)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            named: annotations
                .get(&GHA_RUN_NAMED)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            node: annotations
                .get(&GHA_RUN_NODE)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            unknown_directory: unknown_directories(
                annotations
                    .get(&GHA_RUN_UNKNOWN_DIRECTORY)
                    .unwrap_or_default(),
            ),
        }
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

    /// Returns an iterator over the names of all registered specifier reducers.
    ///
    /// Useful for tests and diagnostics that need to verify which reducers
    /// are included in the pipeline.
    pub fn specifier_reducer_names(&self) -> impl Iterator<Item = &str> {
        self.specifier_reducers.iter().map(|r| r.name())
    }

    pub fn input_snapshots(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Vec::new();
        for name in self
            .graph_reducers
            .iter()
            .flat_map(|r| r.input_snapshots().iter().copied())
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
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
        let default_symbol = SymbolId::new(ctx.interner.intern("default"));

        // Collect file-level imports from all facts.
        let run_marks: FxHashMap<FileId, RunMarks> = ctx
            .facts
            .iter()
            .filter(|(_fid, fact)| fact.annotations.has(&GHA_RUN_TOKENS))
            .map(|(_fid, fact)| (fact.file_id, RunMarks::of(&fact.annotations)))
            .collect();
        let run_tokens_active = self
            .specifier_reducers
            .iter()
            .any(|reducer| reducer.name() == "Gha")
            && !ctx.config.is_some_and(|config| {
                config
                    .plugins
                    .plugins
                    .get("gha")
                    .is_some_and(|entry| entry.is_switched_off())
            });
        let interner = &*ctx.interner;
        let import_work: Vec<_> = ctx
            .facts
            .iter()
            .filter(|(_fid, fact)| fact.category != FileCategory::Source(Language::Python))
            .flat_map(|(_fid, fact)| {
                let from_file_id = fact.file_id;
                let from_path = std::path::PathBuf::from(fact.path.as_str());
                let local_exports_depend_on_imports =
                    mixes_local_exports_and_reexports(&fact.parsed.exports);
                let marks = run_marks.get(&from_file_id);
                fact.parsed
                    .imports
                    .iter()
                    .filter(move |imp| {
                        run_tokens_active
                            || !marks.is_some_and(|marks| {
                                marks.tokens.contains(imp.specifier.resolve(interner))
                            })
                    })
                    .map(move |imp| {
                        (
                            from_file_id,
                            from_path.clone(),
                            imp.specifier,
                            imp.is_type_only,
                            import_flow(imp, default_symbol, local_exports_depend_on_imports),
                            imp.span,
                            imp.is_dynamic,
                            imp.all_specifiers_type,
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
                            named_flow(
                                exp.names
                                    .iter()
                                    .flat_map(|n| {
                                        std::iter::once(n.exported)
                                            .chain((n.local != n.exported).then_some(n.local))
                                    })
                                    .collect(),
                            ),
                            exp.span,
                            false,
                            exp.all_specifiers_type,
                        )),
                        ExportKind::ReExportWildcard { source } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            None,
                            exp.span,
                            false,
                            false,
                        )),
                        ExportKind::ReExportNamespace { source, namespace } => Some((
                            from_file_id,
                            from_path.clone(),
                            *source,
                            exp.is_type_only,
                            Some(SymbolFlow {
                                names: vec![*namespace],
                                is_wildcard: true,
                            }),
                            exp.span,
                            false,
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
                |(from_id, from_path, spec_id, is_type_only, flow, span, is_dynamic, inline)| {
                    let specifier_str = spec_id.resolve(ctx.interner).to_owned();
                    (
                        from_id,
                        from_path,
                        spec_id,
                        specifier_str,
                        is_type_only,
                        flow,
                        span,
                        is_dynamic,
                        inline,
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
        let mut extra_cache: FxHashMap<String, Vec<FileId>> = FxHashMap::default();
        let mut added_cache: FxHashMap<String, Vec<FileId>> = FxHashMap::default();

        let mut importer_source = ImporterSource::default();
        let mut inline_type_imports = soll_resolver::tsconfig::InlineTypeImportCache::default();

        let mut repository_directories: Option<rustc_hash::FxHashSet<String>> = None;
        let mut warned_steps: rustc_hash::FxHashSet<(FileId, String)> =
            rustc_hash::FxHashSet::default();
        let uses_jest = repository_uses_jest(ctx);

        let resolve_loop_start = Instant::now();
        for (
            from_file_id,
            from_path,
            spec_id,
            specifier,
            is_type_only,
            symbol_flow,
            span,
            is_dynamic,
            all_specifiers_type,
        ) in resolved_work
        {
            let from_str = from_path.to_str().unwrap_or("");
            let dir_end = from_str.rfind('/').unwrap_or(0);
            key_buf.clear();
            key_buf.push_str(&from_str[..dir_end]);
            key_buf.push('\0');
            key_buf.push_str(&specifier);
            if is_stylesheet(&from_path)
                || self
                    .specifier_reducers
                    .iter()
                    .any(|reducer| reducer.resolves_per_importing_file(&from_path))
            {
                key_buf.push('\0');
                key_buf.push_str(from_str[dir_end..].trim_start_matches('/'));
            }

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
                    if resolution != SpecifierResolution::Unresolved {
                        attr.record(winner_name, from_str, &specifier);
                    }
                }
            }

            let inline_kept = all_specifiers_type
                && inline_type_imports
                    .keeps_inline_type_imports(&ctx.root.join(&from_path), ctx.vfs);
            let erased_by_compiler = is_type_only || (all_specifiers_type && !inline_kept);

            if !extra_cache.contains_key(key_buf.as_str()) {
                let mut found: Vec<FileId> = Vec::new();
                for reducer in self.specifier_reducers.iter().filter(|reducer| {
                    winner_name.as_deref() == Some(reducer.name())
                        || reducer.adds_edges_beside_any_resolution()
                }) {
                    for target in reducer.extra_resolutions(&specifier, &from_path, ctx) {
                        if !found.contains(&target) {
                            found.push(target);
                        }
                    }
                }
                extra_cache.insert(key_buf.clone(), found);
            }
            if !added_cache.contains_key(key_buf.as_str()) {
                let mut found: Vec<FileId> = Vec::new();
                for reducer in self.specifier_reducers.iter().filter(|reducer| {
                    winner_name.as_deref() == Some(reducer.name())
                        || reducer.adds_edges_beside_any_resolution()
                }) {
                    for target in reducer.added_resolutions(&specifier, &from_path, ctx) {
                        if !found.contains(&target) {
                            found.push(target);
                        }
                    }
                }
                added_cache.insert(key_buf.clone(), found);
            }
            let marks = run_marks.get(&from_file_id);
            let is_run_token = marks.is_some_and(|marks| marks.tokens.contains(&specifier))
                || is_run_script_specifier(&specifier, &from_path);
            let mut extra_targets = if is_run_token {
                Vec::new()
            } else {
                extra_cache
                    .get(key_buf.as_str())
                    .cloned()
                    .unwrap_or_default()
            };
            if let Some(root_target) =
                root_target_of_dot_specifier(&specifier, &from_path, &resolution, ctx)
            {
                if !extra_targets.contains(&root_target) {
                    extra_targets.push(root_target);
                }
            }
            let keeps_package_link = resolution == SpecifierResolution::Unresolved
                && !extra_targets.is_empty()
                && !is_relative_specifier(&specifier)
                && ctx
                    .topology
                    .find_by_name(bare_package_name(&specifier))
                    .is_some();
            let resolution = match resolution {
                SpecifierResolution::Unresolved if !extra_targets.is_empty() => {
                    SpecifierResolution::Resolved {
                        file_id: extra_targets.remove(0),
                    }
                }
                other => other,
            };
            let resolution = match resolution {
                unresolved @ (SpecifierResolution::Unresolved | SpecifierResolution::Skip)
                    if is_run_token
                        && marks.is_some_and(|marks| {
                            marks.node.contains(&specifier)
                                || marks.node.contains(&format!("{specifier}/"))
                        }) =>
                {
                    let folder_only = !marks.is_some_and(|marks| marks.node.contains(&specifier));
                    let path = specifier.replace("/./", "/");
                    let path = if path == "." { "" } else { path.as_str() };
                    let mut candidates = if folder_only {
                        Vec::new()
                    } else {
                        node_extension_candidates(path)
                    };
                    let manifest = if path.is_empty() {
                        "package.json".to_owned()
                    } else {
                        format!("{path}/package.json")
                    };
                    let main = ctx
                        .vfs
                        .read_to_string(&ctx.root.join(manifest))
                        .ok()
                        .and_then(|text| node_main_field(&text));
                    if let Some(main) = main {
                        candidates.extend(node_main_candidates(path, &main));
                    }
                    candidates.extend(node_index_candidates(path));
                    candidates
                        .iter()
                        .map(|candidate| FileId::new(ctx.interner.intern(candidate)))
                        .find(|candidate| ctx.graph.node(*candidate).is_some())
                        .map_or(unresolved, |file_id| SpecifierResolution::Resolved {
                            file_id,
                        })
                }
                other => other,
            };
            let primary = match &resolution {
                SpecifierResolution::Resolved { file_id, .. } => Some(*file_id),
                _ => None,
            };
            if let Some(file_id) = primary {
                extra_targets.retain(|target| *target != file_id);
            }
            if primary.is_some() || !extra_targets.is_empty() {
                let loaded: Vec<String> = primary
                    .into_iter()
                    .chain(extra_targets.iter().copied())
                    .map(|file_id| file_id.resolve(ctx.interner).to_owned())
                    .collect();
                let mut runtimes: Vec<String> = Vec::new();
                for path in &loaded {
                    runtimes.extend(declaration_runtime_sibling(path));
                    if !names_javascript_extension(&specifier) {
                        runtimes.extend(declaration_jsx_sibling(path));
                    }
                }
                if primary.is_some() {
                    runtimes.extend(loaded_javascript_files(
                        &specifier, &from_path, &loaded[0], uses_jest,
                    ));
                }
                if !is_relative_specifier(&specifier) {
                    for path in loaded.iter().skip(usize::from(primary.is_some())) {
                        runtimes.extend(siblings_of_resolved_file(path, uses_jest));
                    }
                }
                for runtime in runtimes {
                    let exists = match ctx.file_set {
                        Some(set) => set.contains(&runtime),
                        None => ctx.vfs.is_file(&ctx.root.join(&runtime)),
                    };
                    if exists {
                        let runtime_id = FileId::new(ctx.interner.intern(&runtime));
                        if Some(runtime_id) != primary && !extra_targets.contains(&runtime_id) {
                            extra_targets.push(runtime_id);
                        }
                    }
                }
            }
            let added_targets: Vec<FileId> = if is_run_token {
                Vec::new()
            } else {
                added_cache
                    .get(key_buf.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|target| Some(*target) != primary && !extra_targets.contains(target))
                    .collect()
            };
            let kind = if is_dynamic {
                EdgeKind::Dynamic
            } else if inline_kept {
                EdgeKind::SideEffect
            } else {
                EdgeKind::Resolved
            };
            match resolution {
                SpecifierResolution::Resolved { file_id, .. } => {
                    ctx.graph.add_edge(FileEdge {
                        from: from_file_id,
                        to: file_id,
                        is_type_only: erased_by_compiler,
                        kind,
                        symbol_flow: symbol_flow.clone(),
                        raw_specifier: Some(spec_id),
                    });
                }
                SpecifierResolution::External { package_name } => {
                    ctx.graph
                        .add_file_to_external_edge(from_file_id, &package_name);
                }
                SpecifierResolution::Unresolved | SpecifierResolution::Skip => {
                    let named =
                        is_run_token && marks.is_some_and(|marks| marks.named.contains(&specifier));
                    let unknown_steps = marks
                        .filter(|_| is_run_token)
                        .and_then(|marks| marks.unknown_directory.get(&specifier));
                    if named || unknown_steps.is_some() {
                        let path = specifier.replace("/./", "/");
                        let directories = repository_directories.get_or_insert_with(|| {
                            ctx.graph
                                .nodes_by_path()
                                .flat_map(|node| {
                                    let path = node.path.as_str();
                                    path.match_indices('/')
                                        .map(|(at, _)| path[..at].to_owned())
                                        .collect::<Vec<_>>()
                                })
                                .collect()
                        });
                        let directory_exists = path
                            .rsplit_once('/')
                            .is_none_or(|(directory, _)| directories.contains(directory));
                        if directory_exists && named {
                            ctx.diagnostics.push(
                                Diagnostic::new(
                                    ErrorCode::MissingRunFile,
                                    format!("{RUN_FILE_MISSING} {path}"),
                                )
                                .with_file(from_path.to_string_lossy().into_owned()),
                            );
                        }
                        if directory_exists {
                            for (step, directory) in unknown_steps.into_iter().flatten() {
                                if warned_steps.insert((from_file_id, step.clone())) {
                                    ctx.diagnostics.push(
                                        Diagnostic::new(
                                            ErrorCode::MissingRunFile,
                                            format!("{RUN_DIRECTORY_UNKNOWN} {directory}"),
                                        )
                                        .with_file(from_path.to_string_lossy().into_owned()),
                                    );
                                }
                            }
                        }
                    }
                    if !is_run_token {
                        let placeholder_id = FileId::new(ctx.interner.intern(&specifier));
                        ctx.graph.add_edge(FileEdge {
                            from: from_file_id,
                            to: placeholder_id,
                            is_type_only: erased_by_compiler,
                            kind: EdgeKind::Unresolved,
                            symbol_flow: symbol_flow.clone(),
                            raw_specifier: Some(spec_id),
                        });
                    }

                    let provision_is_off = ctx.config.is_some_and(|config| {
                        is_relative_specifier(&specifier) && !config.resolve.file_relative
                    });
                    if provision_is_off {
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
                        // source is still readable.
                        if let Some(source) = importer_source.read(&from_path, ctx.root, ctx.vfs) {
                            diag = diag.with_location(span.start_line_column(source));
                        }

                        ctx.diagnostics.push(diag);
                    } else if let Some(reason) = unresolved_reason(&specifier, ctx.topology)
                        .filter(|_| !is_run_token)
                        .filter(|_| !is_stylesheet_package_import(&from_path, &specifier))
                    {
                        let site = ImportSite {
                            file: &from_path,
                            specifier: &specifier,
                            span: Some(span),
                        };
                        let source = importer_source.read(&from_path, ctx.root, ctx.vfs);
                        ctx.diagnostics
                            .push(UnresolvedImport::at_site(&site, source, reason).to_diagnostic());
                    }
                }
            }

            if keeps_package_link {
                ctx.graph.add_edge(FileEdge {
                    from: from_file_id,
                    to: FileId::new(ctx.interner.intern(&specifier)),
                    is_type_only: erased_by_compiler,
                    kind: EdgeKind::Unresolved,
                    symbol_flow: symbol_flow.clone(),
                    raw_specifier: None,
                });
            }

            for target in extra_targets.into_iter().chain(added_targets) {
                ctx.graph.add_edge(FileEdge {
                    from: from_file_id,
                    to: target,
                    is_type_only: erased_by_compiler,
                    kind,
                    symbol_flow: symbol_flow.clone(),
                    raw_specifier: Some(spec_id),
                });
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

        let mut specifier_reducers: Vec<(String, u64)> = Vec::new();
        for reducer in &self.specifier_reducers {
            if specifier_reducers
                .iter()
                .any(|(name, _)| name == reducer.name())
            {
                continue;
            }
            let ns = spec_timing_ns.get(reducer.name()).copied().unwrap_or(0);
            specifier_reducers.push((reducer.name().to_owned(), (ns / 1_000_000) as u64));
        }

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
    /// resolved each specifier.
    fn resolve_specifier_timed_with_winner<'a>(
        &'a self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
        timing_ns: &mut HashMap<&'a str, u128>,
    ) -> (SpecifierResolution, Option<String>) {
        for reducer in &self.specifier_reducers {
            let start = Instant::now();
            let result = reducer.resolve_specifier(specifier, from_file, ctx);
            let elapsed_ns = start.elapsed().as_nanos();
            *timing_ns.entry(reducer.name()).or_insert(0) += elapsed_ns;
            if result != SpecifierResolution::Skip {
                return (result, Some(reducer.name().to_owned()));
            }
        }
        (SpecifierResolution::Skip, None)
    }
}

/// Creates a named symbol flow, or `None` when no name is tracked.
fn named_flow(names: Vec<SymbolId>) -> Option<SymbolFlow> {
    if names.is_empty() {
        None
    } else {
        Some(SymbolFlow::named(names))
    }
}

/// Symbol flow of an import edge, in the name space of the imported file.
///
/// A default import reads the `default` export. A namespace import reads every
/// export, so it tracks no name. The local exports of a file that also
/// re-exports depend on all of its imports, so its import edges track no name.
fn import_flow(
    import: &ImportRecord,
    default_symbol: SymbolId,
    local_exports_depend_on_imports: bool,
) -> Option<SymbolFlow> {
    if local_exports_depend_on_imports || import.namespace.is_some() {
        return None;
    }
    named_flow(
        import
            .default
            .map(|_| default_symbol)
            .into_iter()
            .chain(import.names.iter().map(|n| n.imported))
            .collect(),
    )
}

#[derive(Default)]
struct ImporterSource {
    path: Option<PathBuf>,
    text: Option<String>,
}

impl ImporterSource {
    fn read(&mut self, importer: &Path, root: &Path, vfs: &dyn Vfs) -> Option<&str> {
        if self.path.as_deref() != Some(importer) {
            self.text = vfs.read_to_string(&root.join(importer)).ok();
            self.path = Some(importer.to_path_buf());
        }
        self.text.as_deref()
    }
}

const DECLARATION_RUNTIME_PAIRS: [(&str, &str); 3] =
    [(".d.ts", ".js"), (".d.mts", ".mjs"), (".d.cts", ".cjs")];

fn declaration_runtime_sibling(path: &str) -> Option<String> {
    DECLARATION_RUNTIME_PAIRS
        .iter()
        .find_map(|(declaration, runtime)| {
            path.strip_suffix(declaration)
                .map(|stem| format!("{stem}{runtime}"))
        })
}

fn declaration_jsx_sibling(path: &str) -> Option<String> {
    path.strip_suffix(".d.ts").map(|stem| format!("{stem}.jsx"))
}

const JAVASCRIPT_EXTENSIONS: [&str; 4] = [".js", ".jsx", ".mjs", ".cjs"];

fn names_javascript_extension(specifier: &str) -> bool {
    let path = specifier
        .find(['?', '#'])
        .map_or(specifier, |at| &specifier[..at]);
    JAVASCRIPT_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
}

const SCRIPT_EXTENSIONS: [&str; 9] = [
    ".d.ts", ".mjs", ".js", ".cjs", ".mts", ".cts", ".ts", ".jsx", ".tsx",
];

const LOADER_SCRIPT_ORDERS: [&[&str]; 3] = [
    &[".mjs", ".js", ".mts", ".ts", ".jsx", ".tsx"],
    &[".js"],
    &[".ts", ".tsx", ".d.ts", ".js", ".jsx"],
];

const JEST_SCRIPT_ORDER: &[&str] = &[".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts", ".tsx"];

fn script_orders(jest: bool) -> impl Iterator<Item = &'static [&'static str]> {
    LOADER_SCRIPT_ORDERS
        .into_iter()
        .chain(jest.then_some(JEST_SCRIPT_ORDER))
}

const JEST_RUNNER_PACKAGES: [&str; 6] = [
    "react-scripts",
    "@craco/craco",
    "@nx/jest",
    "@swc/jest",
    "@angular-builders/jest",
    "@react-native/jest-preset",
];

fn names_jest(name: &str) -> bool {
    JEST_RUNNER_PACKAGES.contains(&name)
        || name == "jest"
        || name.starts_with("jest-")
        || name.starts_with("@jest/")
        || name.ends_with("-jest")
}

fn manifest_uses_jest(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Ok(serde_json::Value::Object(manifest)) = serde_json::from_str::<serde_json::Value>(text)
    else {
        return false;
    };
    manifest.contains_key("jest")
        || [
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ]
        .iter()
        .filter_map(|section| manifest.get(*section)?.as_object())
        .any(|section| {
            soll_core::json::sorted_entries(section)
                .iter()
                .any(|(name, _)| names_jest(name))
        })
}

fn repository_uses_jest(ctx: &ReducerContext<'_>) -> bool {
    let is_config = |path: &str| {
        path.rsplit('/')
            .next()
            .is_some_and(|name| name.starts_with("jest.config."))
    };
    let reads_jest = |path: &str| {
        ctx.vfs
            .read_to_string(&ctx.root.join(path))
            .is_ok_and(|text| manifest_uses_jest(&text))
    };
    match ctx.file_set {
        Some(set) => {
            let outside_packages = |path: &&String| {
                !path.starts_with("node_modules/") && !path.contains("/node_modules/")
            };
            set.iter().filter(outside_packages).any(|path| {
                is_config(path)
                    || ((path == "package.json" || path.ends_with("/package.json"))
                        && reads_jest(path))
            })
        }
        None => {
            reads_jest("package.json")
                || ["js", "ts", "mjs", "cjs", "json"].iter().any(|extension| {
                    ctx.vfs
                        .is_file(&ctx.root.join(format!("jest.config.{extension}")))
                })
        }
    }
}

fn loader_can_take_before(sibling: &str, resolved: &str, jest: bool) -> bool {
    script_orders(jest).any(|order| {
        let rank = |extension| order.iter().position(|e| *e == extension);
        match (rank(sibling), rank(resolved)) {
            (Some(sibling), Some(resolved)) => sibling < resolved,
            (Some(_), None) => true,
            _ => false,
        }
    })
}

fn loaded_javascript_files(
    specifier: &str,
    importer: &Path,
    resolved: &str,
    jest: bool,
) -> Vec<String> {
    let path = specifier
        .find(['?', '#'])
        .map_or(specifier, |at| &specifier[..at]);
    let Some(base) = resolve_relative_base(path, importer) else {
        return siblings_of_resolved_file(resolved, jest);
    };
    if JAVASCRIPT_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
    {
        return vec![base];
    }
    let folder = match base.trim_end_matches('/') {
        "." => "",
        folder => folder,
    };
    let index = if folder.is_empty() {
        "index".to_owned()
    } else {
        format!("{folder}/index")
    };
    let candidates = if base.ends_with('/') || folder.is_empty() {
        vec![index]
    } else {
        vec![base, index]
    };
    let Some((stem, extension)) = candidates.into_iter().find_map(|stem| {
        let extension = resolved.strip_prefix(stem.as_str())?.to_owned();
        script_orders(jest)
            .any(|order| order.contains(&extension.as_str()))
            .then_some((stem, extension))
    }) else {
        return Vec::new();
    };
    siblings_with_stem(&stem, &extension, jest)
}

fn siblings_with_stem(stem: &str, extension: &str, jest: bool) -> Vec<String> {
    SCRIPT_EXTENSIONS
        .into_iter()
        .filter(|sibling| loader_can_take_before(sibling, extension, jest))
        .map(|sibling| format!("{stem}{sibling}"))
        .collect()
}

fn siblings_of_resolved_file(resolved: &str, jest: bool) -> Vec<String> {
    if resolved.contains("node_modules/") {
        return Vec::new();
    }
    SCRIPT_EXTENSIONS
        .into_iter()
        .find_map(|extension| {
            resolved
                .strip_suffix(extension)
                .map(|stem| siblings_with_stem(stem, extension, jest))
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod declaration_runtime_tests {
    use super::declaration_runtime_sibling;

    #[test]
    fn declaration_files_map_to_their_runtime_sibling() {
        assert_eq!(
            declaration_runtime_sibling("src/a.d.ts").as_deref(),
            Some("src/a.js")
        );
        assert_eq!(
            declaration_runtime_sibling("src/b.d.mts").as_deref(),
            Some("src/b.mjs")
        );
        assert_eq!(
            declaration_runtime_sibling("src/c.d.cts").as_deref(),
            Some("src/c.cjs")
        );
        assert_eq!(declaration_runtime_sibling("src/a.ts"), None);
        assert_eq!(declaration_runtime_sibling("src/a.js"), None);
    }
}
