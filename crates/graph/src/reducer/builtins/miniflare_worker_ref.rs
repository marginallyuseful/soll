//! GraphReducer that wires Miniflare test files to worker source entry
//! points via wrangler config annotations.
//!
//! Reads `"miniflare_worker_refs"` annotations from the facts map (placed
//! there by `MiniflareWorkerRefCollector`), resolves each ref's
//! `wrangler_config_path` relative to the test file, reads the
//! `"wrangler_config"` annotation from the config file's facts, extracts the
//! `main` field as the entry point, and creates edges:
//! test file -> wrangler config -> entry point.
//!
//! # Pipeline position
//!
//! Registered as an always-on [`GraphReducer`]. It runs after all specifier
//! reducers have resolved import edges and before enrichment reducers attach
//! metadata.

use std::path::PathBuf;

use soll_core::{Diagnostic, ErrorCode, FileId};
use soll_facts::custom::miniflare_worker_ref::MiniflareWorkerRef;
use soll_facts::custom::wrangler_config::WranglerConfig;

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// GraphReducer that wires Miniflare test files to worker source entry
/// points via wrangler config.
///
/// For each test file with `"miniflare_worker_refs"` annotations:
/// 1. Reads the wrangler config path from the `MiniflareWorkerRef`.
/// 2. Finds the `"wrangler_config"` annotation for that config file.
/// 3. Reads the `main` field to determine the source entry point.
/// 4. Creates edges: test file -> wrangler config file -> source entry point.
///
/// Edges use `EdgeKind::Resolved` so soll's transitive closure includes
/// the full worker dependency tree.
#[derive(Debug)]
pub struct MiniflareWorkerRefReducer;

impl MiniflareWorkerRefReducer {
    /// Creates a new `MiniflareWorkerRefReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for MiniflareWorkerRefReducer {
    /// Returns a new `MiniflareWorkerRefReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for MiniflareWorkerRefReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "MiniflareWorkerRef"
    }

    /// Apply Miniflare worker ref reduction to the graph.
    ///
    /// Scans for `"miniflare_worker_refs"` annotations, resolves wrangler
    /// config paths relative to the test file, reads the `"wrangler_config"`
    /// annotation from the config file's facts, and creates edges linking
    /// the test file through the config to the worker entry point.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Collect all (test_file_id, test_path, Vec<MiniflareWorkerRef>).
        let test_files: Vec<(FileId, String, Vec<MiniflareWorkerRef>)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let refs: Vec<MiniflareWorkerRef> =
                    fact.annotations.get("miniflare_worker_refs")?;
                if refs.is_empty() {
                    return None;
                }
                Some((fact.file_id, fact.path.as_str().to_owned(), refs))
            })
            .collect();

        if test_files.is_empty() {
            return;
        }

        // Step 2: Build a lookup from config path -> (file_id, WranglerConfig)
        // by scanning all facts for "wrangler_config" annotations.
        let config_facts: Vec<(String, FileId, WranglerConfig)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let config: WranglerConfig = fact.annotations.get("wrangler_config")?;
                Some((fact.path.as_str().to_owned(), fact.file_id, config))
            })
            .collect();

        // Step 3: Process each test file's refs.
        // Collect all edges and diagnostics to avoid borrow conflicts with ctx.
        let mut edges_to_add: Vec<FileEdge> = Vec::new();
        let mut diagnostics_to_add: Vec<Diagnostic> = Vec::new();

        for (test_file_id, test_path, refs) in &test_files {
            let test_dir = parent_dir(test_path);

            for worker_ref in refs {
                // Skip refs with no config path (diagnostic already emitted by collector).
                let config_rel_path = match &worker_ref.wrangler_config_path {
                    Some(p) => p,
                    None => continue,
                };

                // Resolve config path relative to test file directory.
                let resolved_config_path = resolve_relative_path(&test_dir, config_rel_path);

                // Find the config in our config_facts lookup.
                let config_entry = config_facts
                    .iter()
                    .find(|(path, _, _)| *path == resolved_config_path);

                let (_, config_file_id, wrangler_config) = match config_entry {
                    Some(entry) => entry,
                    None => {
                        // Config file not in the facts/graph — emit diagnostic.
                        diagnostics_to_add.push(
                            Diagnostic::new(
                                ErrorCode::WranglerConfigMissing,
                                format!(
                                    "miniflare worker ref in {} points to config {} which is not in the graph",
                                    test_path, resolved_config_path
                                ),
                            )
                            .with_file(test_path.clone()),
                        );
                        continue;
                    }
                };

                // Create edge: test file -> config file.
                edges_to_add.push(FileEdge {
                    from: *test_file_id,
                    to: *config_file_id,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                });

                // Read the main field from the wrangler config.
                let main_field = match &wrangler_config.main {
                    Some(m) => m,
                    None => {
                        // No main field — WranglerMainMissing already emitted by collector.
                        continue;
                    }
                };

                // Resolve entry point relative to the config file's directory.
                let config_dir = parent_dir(&resolved_config_path);
                let entry_rel = if config_dir.is_empty() {
                    main_field.clone()
                } else {
                    format!("{config_dir}/{main_field}")
                };

                // Find the entry point file_id in the graph.
                let entry_file_id = FileId::new(ctx.interner.intern(&entry_rel));
                if ctx.graph.node(entry_file_id).is_some() {
                    // Create edge: config file -> entry point.
                    edges_to_add.push(FileEdge {
                        from: *config_file_id,
                        to: entry_file_id,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                    });
                } else {
                    // Entry point not in graph — emit diagnostic.
                    diagnostics_to_add.push(
                        Diagnostic::new(
                            ErrorCode::WranglerEntryUnresolved,
                            format!(
                                "wrangler config {} entry point `{}` could not be resolved",
                                resolved_config_path, main_field
                            ),
                        )
                        .with_file(resolved_config_path.clone()),
                    );
                }
            }
        }

        // Apply collected edges.
        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }

        // Apply collected diagnostics.
        for diag in diagnostics_to_add {
            ctx.diagnostics.push(diag);
        }
    }
}

/// Returns the parent directory of a root-relative path.
///
/// For `"packages/api/test/worker.test.ts"` returns `"packages/api/test"`.
/// For `"bunfig.toml"` returns `""` (empty = root).
fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(pos) => path[..pos].to_owned(),
        None => String::new(),
    }
}

/// Resolve a relative specifier against a base directory.
///
/// For base dir `"packages/api/test"` and specifier `"../wrangler.toml"`,
/// returns `"packages/api/wrangler.toml"`. Handles `../` by walking up
/// path segments.
fn resolve_relative_path(base_dir: &str, specifier: &str) -> String {
    let base = if base_dir.is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from(base_dir)
    };
    let joined = base.join(specifier);

    // Normalize by walking components.
    let mut segments: Vec<&str> = Vec::new();
    for component in joined.components() {
        match component {
            std::path::Component::Normal(s) => {
                if let Some(s) = s.to_str() {
                    segments.push(s);
                }
            }
            std::path::Component::ParentDir => {
                segments.pop();
            }
            std::path::Component::CurDir => {}
            _ => {}
        }
    }

    segments.join("/")
}
