//! Tests for `BarrelClassifierReducer` star-export diagnostics.

use std::path::Path;

use filescope_core::{DiagnosticBag, ErrorCode, Interner, MemoryFs, WorkspaceTopology};
use filescope_facts::collection::{collect_facts, CollectFactsContext};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_graph::base_build::BaseGraphBuilder;
use filescope_graph::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use filescope_graph::reducer::cache::ReducerCache;
use filescope_graph::reducer::pipeline::Pipeline;
use filescope_graph::reducer::types::ReducerContext;

fn run_barrel_classifier(files: &[(&str, &str)]) -> DiagnosticBag {
    let mut fs = MemoryFs::new();
    let mut paths = Vec::new();
    for (path, content) in files {
        fs.add_file(path, content);
        paths.push(std::path::PathBuf::from(*path));
    }

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root: Path::new("/p"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (facts, _profile, _timing) = collect_facts(&paths, &mut interner, &mut diag, &ctx, None);
    let mut graph = BaseGraphBuilder::build(&facts, Path::new("/p"), &mut interner);

    let topology = WorkspaceTopology::empty();
    let pipeline = Pipeline::new().add_enrichment_reducer(BarrelClassifierReducer::new());
    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    pipeline.execute(&mut ctx, None);
    diag
}

#[test]
fn star_export_diagnostic_barrel_with_star_emits_diagnostic() {
    let diag = run_barrel_classifier(&[
        ("/p/src/a.ts", "export const a = 1;"),
        ("/p/src/index.ts", "export * from './a';"),
    ]);

    let star_diags: Vec<_> = diag
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::StarExportInBarrel)
        .collect();

    assert_eq!(
        star_diags.len(),
        1,
        "expected exactly one StarExportInBarrel diagnostic"
    );
}

#[test]
fn star_export_diagnostic_barrel_without_star_no_diagnostic() {
    let diag = run_barrel_classifier(&[
        ("/p/src/a.ts", "export const a = 1;"),
        ("/p/src/index.ts", "export { a } from './a';"),
    ]);

    let star_diags: Vec<_> = diag
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::StarExportInBarrel)
        .collect();

    assert!(
        star_diags.is_empty(),
        "expected no StarExportInBarrel diagnostics"
    );
}

#[test]
fn star_export_diagnostic_mixed_barrel_with_star_emits_diagnostic() {
    let diag = run_barrel_classifier(&[
        ("/p/src/a.ts", "export const a = 1;"),
        (
            "/p/src/mixed.ts",
            "export * from './a';\nexport const b = 1;",
        ),
    ]);

    let star_diags: Vec<_> = diag
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::StarExportInBarrel)
        .collect();

    assert_eq!(
        star_diags.len(),
        1,
        "mixed barrel with star re-export must produce StarExportInBarrel"
    );
}

#[test]
fn star_export_diagnostic_message_contains_specifier() {
    let diag = run_barrel_classifier(&[
        ("/p/src/utils.ts", "export const util = 1;"),
        ("/p/src/index.ts", "export * from './utils';"),
    ]);

    let star_diag = diag
        .diagnostics()
        .iter()
        .find(|d| d.code == ErrorCode::StarExportInBarrel)
        .expect("expected a StarExportInBarrel diagnostic");

    assert!(
        star_diag.message.contains("./utils"),
        "diagnostic message must contain the specifier './utils', got: {}",
        star_diag.message
    );
}
