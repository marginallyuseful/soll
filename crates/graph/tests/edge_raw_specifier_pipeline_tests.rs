//! Tests that the resolver pipeline populates `FileEdge.raw_specifier`
//! with the raw source-text specifier for every edge originating from a
//! parsed import or re-export.
//!
//! Covers four cases: a plain relative import, a tsconfig-paths-aliased
//! import, an unresolved relative import (placeholder edge), and a
//! `export * from "..."` re-export.

use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::EdgeKind;

/// Builds a graph from an in-memory fixture and returns the build result.
fn build(
    fs: &MemoryFs,
    files: &[std::path::PathBuf],
    cfg: SollConfig,
) -> soll_graph::GraphBuildResult {
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_config(cfg)
        .build(&input, &mut ReducerCache::new());
    result
}

/// (a) An import statement `import x from "./utils"` produces an edge
/// whose `raw_specifier` is `Some("./utils")`.
#[test]
fn edge_raw_specifier_pipeline_resolved_relative_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/utils.ts", "export const a = 1;");
    fs.add_file("/p/src/index.ts", r#"import { a } from "./utils";"#);

    let cfg = SollConfig::default();
    let files = vec!["/p/src/index.ts".into(), "/p/src/utils.ts".into()];
    let result = build(&fs, &files, cfg);

    let entry = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/index.ts")
        .expect("entry node must exist");
    let utils = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/utils.ts")
        .expect("utils node must exist");

    let edge = result
        .graph
        .imports(entry.file_id)
        .find(|e| e.to == utils.file_id)
        .expect("expected an edge from index.ts to utils.ts");

    let raw = edge
        .raw_specifier
        .expect("resolved edge must carry raw_specifier");
    assert_eq!(
        raw.resolve(&result.interner),
        "./utils",
        "raw_specifier should preserve the source-text specifier"
    );
}

/// (b) A tsconfig-paths-aliased import `import x from "@/utils"` produces an
/// edge whose `raw_specifier` is `Some("@/utils")` and whose `to` resolves
/// to the on-disk file via the alias.
#[test]
fn edge_raw_specifier_pipeline_tsconfig_aliased_import() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#,
    );
    fs.add_file("/p/src/entry.ts", r#"import { a } from "@/utils";"#);
    fs.add_file("/p/src/utils/index.ts", "export const a = 1;");

    let mut cfg = SollConfig::default();
    cfg.resolve.tsconfig_paths = true;

    let files = vec!["/p/src/entry.ts".into(), "/p/src/utils/index.ts".into()];
    let result = build(&fs, &files, cfg);

    let entry = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/entry.ts")
        .expect("entry node must exist");
    let utils = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/utils/index.ts")
        .expect("utils node must exist");

    let edge = result
        .graph
        .imports(entry.file_id)
        .find(|e| e.to == utils.file_id)
        .expect("expected an edge from entry.ts to src/utils/index.ts via @/* alias");

    let raw = edge
        .raw_specifier
        .expect("aliased edge must carry raw_specifier");
    assert_eq!(
        raw.resolve(&result.interner),
        "@/utils",
        "raw_specifier should preserve the unresolved alias text"
    );
}

/// (c) An unresolved relative specifier still produces a placeholder edge
/// with `kind == Unresolved` and `raw_specifier == Some("./missing")`.
#[test]
fn edge_raw_specifier_pipeline_unresolved_placeholder() {
    let mut fs = MemoryFs::new();
    // Only the importing file exists; the target is intentionally absent.
    fs.add_file("/p/src/index.ts", r#"import { a } from "./missing";"#);

    let cfg = SollConfig::default();
    let files = vec!["/p/src/index.ts".into()];
    let result = build(&fs, &files, cfg);

    let entry = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/index.ts")
        .expect("entry node must exist");

    let edge = result
        .graph
        .imports(entry.file_id)
        .find(|e| e.kind == EdgeKind::Unresolved)
        .expect("expected an unresolved placeholder edge for ./missing");

    let raw = edge
        .raw_specifier
        .expect("unresolved placeholder edge must still carry raw_specifier");
    assert_eq!(
        raw.resolve(&result.interner),
        "./missing",
        "raw_specifier should preserve the unresolvable source text"
    );
}

/// (d) A re-export `export * from "./bar"` produces an edge whose
/// `raw_specifier` is `Some("./bar")`.
#[test]
fn edge_raw_specifier_pipeline_reexport_wildcard() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/bar.ts", "export const b = 2;");
    fs.add_file("/p/src/index.ts", r#"export * from "./bar";"#);

    let cfg = SollConfig::default();
    let files = vec!["/p/src/index.ts".into(), "/p/src/bar.ts".into()];
    let result = build(&fs, &files, cfg);

    let entry = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/index.ts")
        .expect("entry node must exist");
    let bar = result
        .graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == "src/bar.ts")
        .expect("bar node must exist");

    let edge = result
        .graph
        .imports(entry.file_id)
        .find(|e| e.to == bar.file_id)
        .expect("expected a re-export edge from index.ts to bar.ts");

    let raw = edge
        .raw_specifier
        .expect("re-export edge must carry raw_specifier");
    assert_eq!(
        raw.resolve(&result.interner),
        "./bar",
        "raw_specifier should preserve the re-export source text"
    );
}
