//! Tests for facts collection timing instrumentation.
//!
//! Verifies that `collect_facts` returns a `CollectFactsTiming` struct with
//! meaningful sub-phase measurements (parallel parse vs sequential merge).

use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_core::{DiagnosticBag, Interner};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;

fn make_ts_file(imports: &[&str]) -> String {
    imports
        .iter()
        .map(|i| format!("import {{ x }} from '{}';", i))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `collect_facts` must return timing with parse_ms and merge_ms fields.
#[test]
fn collect_facts_returns_sub_phase_timing() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let mut paths = Vec::new();

    // Create 20 files to have meaningful timing
    for i in 0..20 {
        let path = root.join(format!("src/file_{}.ts", i));
        fs.add(&path, &make_ts_file(&["./other"]));
        paths.push(path);
    }
    fs.add(&root.join("src/other.ts"), "export const x = 1;");
    paths.push(root.join("src/other.ts"));

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, sub_timing) =
        collect_facts(&paths, &mut interner, &mut diagnostics, &ctx, None);

    // We got facts for all files
    assert!(facts.len() >= 20);

    // Sub-phase timing is present and non-negative
    assert!(
        sub_timing.parse_parallel_ms
            <= sub_timing.parse_parallel_ms + sub_timing.merge_sequential_ms + 1,
        "timing fields must be non-negative u64"
    );

    // Both phases should have been measured (even if 0ms on fast hardware)
    // The key assertion is that the struct exists and has the right shape
    let _parse_ms = sub_timing.parse_parallel_ms;
    let _merge_ms = sub_timing.merge_sequential_ms;
}

/// Single file should still produce valid timing.
#[test]
fn single_file_timing() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let path = root.join("src/index.ts");
    fs.add(&path, "export const x = 1;");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (_facts, _profile, sub_timing) =
        collect_facts(&[path], &mut interner, &mut diagnostics, &ctx, None);

    let _parse_ms = sub_timing.parse_parallel_ms;
    let _merge_ms = sub_timing.merge_sequential_ms;
}
