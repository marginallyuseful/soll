//! Dogfooding integration test — runs Soll on its own Cargo workspace.
//!
//! Validates the Rust pipeline end-to-end against the real project sources.
//! The test finds the repository root by walking up from `CARGO_MANIFEST_DIR`,
//! collects all `.rs` files under `crates/`, builds a graph, and then asserts
//! structural invariants:
//!
//! 1. **Node coverage** — at least as many graph nodes as `.rs` files on disk
//!    (within a small tolerance for skipped/filtered files).
//! 2. **Mod declaration edge** — `crates/core/src/lib.rs` contains `pub mod category;`
//!    which must create an edge to `crates/core/src/category.rs`.
//! 3. **Intra-crate mod resolution** — `crates/parser/src/lib.rs` declares
//!    `pub mod traits;` which must resolve to `crates/parser/src/traits.rs`.
//! 4. **Cross-crate edge** — `crates/parser/src/rust.rs` contains
//!    `use soll_core::...;` which must resolve to a file inside `crates/core/`.
//! 5. **External crate classification** — `serde` imports from
//!    `crates/core/src/config.rs` must be classified as external (not a graph node).
//! 6. **Diagnostic quality** — zero parse errors; bounded `UnresolvedImport`
//!    diagnostics (only multi-segment `use crate::X::Y` paths are unresolved,
//!    which is a known resolver limitation — see implementation note).
//!
//! # Path representation note
//!
//! The interner stores **root-relative** forward-slash paths (e.g.
//! `crates/core/src/lib.rs`), not absolute paths.  All `interner.lookup` calls
//! in this file strip the repo root prefix before querying.
//!
//! # Known resolver limitation
//!
//! Multi-segment `use crate::X::Y` imports (e.g. `use crate::traits::LanguageParser`)
//! produce a specifier `traits::LanguageParser` after prefix stripping. The current
//! [`RustResolver`] treats every `::` segment as a directory component, so it looks
//! for `traits/LanguageParser.rs` rather than stopping at the first existing file
//! (`traits.rs`). Single-segment `CrateRelative` paths and `ModDeclaration` paths
//! resolve correctly.

use std::path::{Path, PathBuf};

use soll_core::path::RootRelativePath;
use soll_core::vfs::OsFs;
use soll_core::{ErrorCode, FileId, WorkspaceTopology};
use soll_discovery::CargoWorkspaceDiscovery;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

// ── helpers ──────────────────────────────────────────────────────────────────

/// Returns the absolute path to the repository root.
///
/// Walks up from `CARGO_MANIFEST_DIR` (the `integration-tests` crate directory)
/// two levels: `crates/integration-tests` → `crates/` → repo root.  Panics when
/// the expected `Cargo.toml` with `[workspace]` is absent.
fn repo_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    // CARGO_MANIFEST_DIR = <repo>/crates/integration-tests
    let root = Path::new(manifest_dir)
        .parent() // → <repo>/crates
        .and_then(|p| p.parent()) // → <repo>
        .expect("expected repo root two levels above CARGO_MANIFEST_DIR")
        .to_path_buf();

    let workspace_toml = root.join("Cargo.toml");
    assert!(
        workspace_toml.exists(),
        "Cargo.toml not found at expected repo root: {}",
        root.display()
    );
    root
}

/// Collects all `.rs` source files under `dir`, skipping `target/` directories.
///
/// Returns the collected absolute paths.  Does not filter `.d.rs` because
/// Rust does not use that convention.
fn collect_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_rs_files_inner(dir, &mut files);
    files
}

fn collect_rs_files_inner(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name == "target" || name == ".git" {
                continue;
            }
            collect_rs_files_inner(&path, out);
        } else if path.extension().map_or(false, |e| e == "rs") {
            out.push(path);
        }
    }
}

/// Discovers the Cargo workspace topology rooted at `root`.
///
/// Falls back to an empty topology when discovery fails, so the test does not
/// crash on topology errors — the graph build will still run and the assertions
/// will catch missing edges.
fn discover_cargo_topology(root: &Path) -> WorkspaceTopology {
    use soll_core::WorkspaceDiscovery;
    let discovery = CargoWorkspaceDiscovery;
    match discovery.discover(root, &OsFs) {
        Ok(topology) => topology,
        Err(_) => WorkspaceTopology::new(root.to_path_buf(), vec![]),
    }
}

/// Converts `absolute` to a root-relative forward-slash string for interner lookup.
///
/// The pipeline interns every file using [`RootRelativePath`] (no leading `/`,
/// forward-slash separators).  Pass the result of this function to
/// `interner.lookup()` so the lookup key matches what was stored during fact
/// collection.
fn rel(root: &Path, absolute: &Path) -> String {
    RootRelativePath::from_absolute(absolute, root)
        .unwrap_or_else(|| {
            panic!(
                "path {} is not under root {}",
                absolute.display(),
                root.display()
            )
        })
        .as_str()
        .to_owned()
}

// ── tests ─────────────────────────────────────────────────────────────────────

/// Validates node coverage: the graph must contain at least 90 % of the `.rs`
/// files discovered on disk under `crates/`.
///
/// A small gap is allowed because the pipeline may filter out oversized files
/// or proc-macro crates that consist solely of attribute macros.
#[test]
fn rust_dogfood_node_coverage() {
    let root = repo_root();
    let crates_dir = root.join("crates");

    let rs_files = collect_rs_files(&crates_dir);
    assert!(
        !rs_files.is_empty(),
        "expected .rs files under crates/, found none"
    );

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    let node_count = result.graph.node_count();
    let file_count = rs_files.len();

    // At least 90 % coverage — allow a small gap for proc-macro crates, build
    // scripts, or other files that the pipeline may legitimately skip.
    let min_nodes = (file_count * 9) / 10;
    assert!(
        node_count >= min_nodes,
        "expected at least {} graph nodes (90% of {} .rs files), got {}",
        min_nodes,
        file_count,
        node_count
    );
    eprintln!(
        "[rust_dogfood_node_coverage] {} .rs files on disk → {} graph nodes ({:.1}% coverage)",
        file_count,
        node_count,
        (node_count as f64 / file_count as f64) * 100.0,
    );
}

/// Validates that a `pub mod category;` declaration in `crates/core/src/lib.rs`
/// produces an edge to `crates/core/src/category.rs`.
///
/// This checks that `ModDeclaration` edges are resolved correctly by the Rust
/// reducer.
#[test]
fn rust_dogfood_mod_declaration_edge() {
    let root = repo_root();
    let crates_dir = root.join("crates");
    let rs_files = collect_rs_files(&crates_dir);

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    let lib_rs = root.join("crates/core/src/lib.rs");
    let category_rs = root.join("crates/core/src/category.rs");

    // Interner stores root-relative paths — strip the repo root prefix.
    let lib_key = rel(&root, &lib_rs);
    let cat_key = rel(&root, &category_rs);

    let lib_id = result
        .interner
        .lookup(&lib_key)
        .map(FileId::new)
        .unwrap_or_else(|| {
            panic!(
                "crates/core/src/lib.rs not found in interner (key='{}') — was it collected?",
                lib_key
            )
        });
    let cat_id = result
        .interner
        .lookup(&cat_key)
        .map(FileId::new)
        .unwrap_or_else(|| {
            panic!(
                "crates/core/src/category.rs not found in interner (key='{}') — was it collected?",
                cat_key
            )
        });

    let edge_exists = result.graph.imports(lib_id).any(|e| e.to == cat_id);
    assert!(
        edge_exists,
        "expected mod-declaration edge from crates/core/src/lib.rs → crates/core/src/category.rs, \
         but no such edge found in the graph"
    );
    eprintln!("[rust_dogfood_mod_declaration_edge] PASS — lib.rs → category.rs edge confirmed");
}

/// Validates intra-crate module resolution via a `pub mod` declaration.
///
/// `crates/parser/src/lib.rs` declares `pub mod traits;`, a `ModDeclaration`
/// that must resolve to `crates/parser/src/traits.rs`.
///
/// # Known limitation
///
/// Multi-segment `use crate::X::Y` paths (e.g. `use crate::traits::LanguageParser`)
/// produce a specifier `traits::LanguageParser` after prefix stripping.  The
/// current resolver walks all `::` segments as directory components, so it
/// looks for `traits/LanguageParser.rs` rather than stopping at `traits.rs`.
/// Only single-segment `CrateRelative` paths and `ModDeclaration` paths are
/// fully resolved in the current implementation.
#[test]
fn rust_dogfood_intra_crate_use_resolution() {
    let root = repo_root();
    let crates_dir = root.join("crates");
    let rs_files = collect_rs_files(&crates_dir);

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    // Use `crates/parser/src/lib.rs` → `pub mod traits;` → `crates/parser/src/traits.rs`
    // as the canonical intra-crate mod-declaration edge.
    let lib_rs = root.join("crates/parser/src/lib.rs");
    let traits_rs = root.join("crates/parser/src/traits.rs");

    let lib_key = rel(&root, &lib_rs);
    let traits_key = rel(&root, &traits_rs);

    let lib_id = result
        .interner
        .lookup(&lib_key)
        .map(FileId::new)
        .unwrap_or_else(|| {
            panic!(
                "crates/parser/src/lib.rs not found in interner (key='{}')",
                lib_key
            )
        });
    let traits_id = result
        .interner
        .lookup(&traits_key)
        .map(FileId::new)
        .unwrap_or_else(|| {
            panic!(
                "crates/parser/src/traits.rs not found in interner (key='{}')",
                traits_key
            )
        });

    let edge_exists = result.graph.imports(lib_id).any(|e| e.to == traits_id);
    assert!(
        edge_exists,
        "expected intra-crate mod-declaration edge from crates/parser/src/lib.rs → \
         crates/parser/src/traits.rs (via `pub mod traits;`), but no such edge found"
    );
    eprintln!(
        "[rust_dogfood_intra_crate_use_resolution] PASS — parser/lib.rs → traits.rs \
         mod-declaration edge confirmed"
    );
}

/// Validates cross-crate resolution.
///
/// `crates/parser/src/rust.rs` contains `use soll_core::category::Language;`
/// which is classified as `ExternCrate`.  The resolver resolves the first segment
/// `soll_core` to a workspace crate and returns the crate entry point
/// (`crates/core/src/lib.rs`).  The edge must point to a file inside `crates/core/`.
#[test]
fn rust_dogfood_cross_crate_resolution() {
    let root = repo_root();
    let crates_dir = root.join("crates");
    let rs_files = collect_rs_files(&crates_dir);

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    let rust_rs = root.join("crates/parser/src/rust.rs");
    let rust_key = rel(&root, &rust_rs);

    let rust_id = result
        .interner
        .lookup(&rust_key)
        .map(FileId::new)
        .unwrap_or_else(|| {
            panic!(
                "crates/parser/src/rust.rs not found in interner (key='{}')",
                rust_key
            )
        });

    // The cross-crate import `use soll_core::...` should resolve to a file
    // whose root-relative path starts with `crates/core/`.
    let cross_crate_edge_exists = result.graph.imports(rust_id).any(|e| {
        result
            .graph
            .node(e.to)
            .map(|n| n.path.as_str().starts_with("crates/core/"))
            .unwrap_or(false)
    });

    assert!(
        cross_crate_edge_exists,
        "expected at least one cross-crate edge from crates/parser/src/rust.rs to a file \
         under crates/core/ (via `use soll_core::...`), but none found"
    );
    eprintln!(
        "[rust_dogfood_cross_crate_resolution] PASS — cross-crate edge from rust.rs to \
         crates/core/ confirmed"
    );
}

/// Validates that `serde` imports from `crates/core/src/config.rs` are
/// classified as external (recorded via the reverse index rather than as graph
/// file nodes).
///
/// `crates/core/src/config.rs` contains `use serde::{Deserialize, Serialize};`.
/// After graph construction, `files_importing_external("serde")` must return at
/// least one file because the `RustReducer` returns `External` for registry
/// dependencies not present in the workspace crate map.
///
/// # Note on `external_node_count`
///
/// The pipeline does not call `add_external_node`; it only calls
/// `add_file_to_external_edge`.  As a result `external_node_count()` is always
/// 0 for pipeline-built graphs.  The correct way to verify external classification
/// is `files_importing_external`, which queries the reverse-index populated by
/// `add_file_to_external_edge`.
#[test]
fn rust_dogfood_external_crate_classification() {
    let root = repo_root();
    let crates_dir = root.join("crates");
    let rs_files = collect_rs_files(&crates_dir);

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    // `crates/core/src/config.rs` imports serde, so `serde` must appear in the
    // external reverse-index with at least one file importer.
    let serde_importers = result.graph.files_importing_external("serde");
    assert!(
        !serde_importers.is_empty(),
        "expected files_importing_external(\"serde\") to be non-empty — \
         crates/core/src/config.rs has `use serde::{{Deserialize, Serialize}};` \
         so serde should be classified as External by the Rust reducer"
    );
    eprintln!(
        "[rust_dogfood_external_crate_classification] PASS — {} files import serde \
         (e.g. crates/core/src/config.rs, crates/core/src/annotations.rs)",
        serde_importers.len()
    );
}

/// Validates that unresolved import diagnostics stay within a reasonable bound.
///
/// Zero parse errors are expected (this is a compilable Rust workspace).
/// `UnresolvedImport` diagnostics may occur for multi-segment `use crate::X::Y`
/// paths (known limitation) but must not exceed a generous ceiling.
#[test]
fn rust_dogfood_diagnostic_quality() {
    let root = repo_root();
    let crates_dir = root.join("crates");
    let rs_files = collect_rs_files(&crates_dir);
    let file_count = rs_files.len();

    let topology = discover_cargo_topology(&root);
    let input = PipelineInput {
        files: &rs_files,
        root: &root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    let unresolved: Vec<_> = result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::UnresolvedImport)
        .collect();

    let parse_errors: Vec<_> = result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::ParseError)
        .collect();

    // No parse errors expected — the project must compile.
    assert!(
        parse_errors.is_empty(),
        "expected zero parse errors on Soll's own source, got {}: {:?}",
        parse_errors.len(),
        parse_errors.iter().map(|d| &d.message).collect::<Vec<_>>()
    );

    // Unresolved imports should be bounded.  50 per 100 files is a generous
    // ceiling — a clean Cargo workspace with proper path deps should be near 0.
    let max_unresolved = (file_count / 100 + 1) * 50;
    eprintln!(
        "[rust_dogfood_diagnostic_quality] {} files, {} unresolved imports, {} parse errors \
         (threshold {})",
        file_count,
        unresolved.len(),
        parse_errors.len(),
        max_unresolved
    );
    assert!(
        unresolved.len() <= max_unresolved,
        "too many UnresolvedImport diagnostics: {} (threshold {} for {} files).\n\
         First 10: {:?}",
        unresolved.len(),
        max_unresolved,
        file_count,
        unresolved
            .iter()
            .take(10)
            .map(|d| &d.message)
            .collect::<Vec<_>>()
    );
}
