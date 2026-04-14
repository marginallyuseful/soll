//! Integration tests verifying that ExtensionIndex is wired through the
//! pipeline and produces identical graph output to the FxHashSet-based
//! `probe_extensions_with_set` path.
//!
//! These tests build a graph using `FactsPipelineBuilder` with an
//! `ExtensionIndex` and verify that relative imports resolve correctly.

use std::path::PathBuf;

use rustc_hash::FxHashSet;

use soll_core::vfs::MemoryFs;
use soll_core::WorkspaceTopology;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_resolver::extension_probing::{
    build_extension_index, probe_extensions_with_index, probe_extensions_with_set,
};

/// Verifies that the extension index produces the same resolution as the
/// file-set probe for every specifier in a realistic file set.
#[test]
fn index_matches_set_for_extensionless_specifiers() {
    let files = &[
        "src/app.ts",
        "src/utils.ts",
        "src/comp.tsx",
        "src/lib/index.ts",
        "src/types.d.ts",
        "src/mod.mts",
        "src/legacy.cts",
    ];
    let set: FxHashSet<String> = files.iter().map(|f| f.to_string()).collect();
    let idx = build_extension_index(&set);

    // Extensionless
    assert_eq!(
        probe_extensions_with_index("src/app", &idx),
        probe_extensions_with_set("src/app", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/utils", &idx),
        probe_extensions_with_set("src/utils", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/comp", &idx),
        probe_extensions_with_set("src/comp", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/types", &idx),
        probe_extensions_with_set("src/types", &set).as_deref()
    );

    // Directory index
    assert_eq!(
        probe_extensions_with_index("src/lib", &idx),
        probe_extensions_with_set("src/lib", &set).as_deref()
    );

    // JS remap
    assert_eq!(
        probe_extensions_with_index("src/app.js", &idx),
        probe_extensions_with_set("src/app.js", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/comp.jsx", &idx),
        probe_extensions_with_set("src/comp.jsx", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/mod.mjs", &idx),
        probe_extensions_with_set("src/mod.mjs", &set).as_deref()
    );
    assert_eq!(
        probe_extensions_with_index("src/legacy.cjs", &idx),
        probe_extensions_with_set("src/legacy.cjs", &set).as_deref()
    );

    // Explicit TS
    assert_eq!(
        probe_extensions_with_index("src/app.ts", &idx),
        probe_extensions_with_set("src/app.ts", &set).as_deref()
    );

    // Missing
    assert_eq!(
        probe_extensions_with_index("src/nonexistent", &idx),
        probe_extensions_with_set("src/nonexistent", &set).as_deref()
    );
}

/// Verifies that priority rules are preserved: .ts wins over .tsx wins over
/// .d.ts, and extensionless wins over directory index.
#[test]
fn index_priority_matches_set_when_multiple_candidates() {
    let files = &[
        "src/foo.ts",
        "src/foo.tsx",
        "src/bar.tsx",
        "src/bar.d.ts",
        "src/baz.ts",
        "src/baz/index.ts",
    ];
    let set: FxHashSet<String> = files.iter().map(|f| f.to_string()).collect();
    let idx = build_extension_index(&set);

    // .ts beats .tsx
    assert_eq!(
        probe_extensions_with_index("src/foo", &idx),
        probe_extensions_with_set("src/foo", &set).as_deref()
    );
    // .tsx beats .d.ts
    assert_eq!(
        probe_extensions_with_index("src/bar", &idx),
        probe_extensions_with_set("src/bar", &set).as_deref()
    );
    // extensionless beats directory index
    assert_eq!(
        probe_extensions_with_index("src/baz", &idx),
        probe_extensions_with_set("src/baz", &set).as_deref()
    );
}

/// Verifies that the pipeline still works with `file_set` and no extension_index.
/// This is a smoke test ensuring the existing behavior is preserved.
#[test]
fn pipeline_without_extension_index_resolves_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/app.ts", "import { foo } from './utils';");
    fs.add_file("/project/src/utils.ts", "export const foo = 1;");
    let paths = vec![
        PathBuf::from("/project/src/app.ts"),
        PathBuf::from("/project/src/utils.ts"),
    ];

    let file_set: FxHashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let root = PathBuf::from("/project");
    let topology = WorkspaceTopology::empty();

    let input = PipelineInput {
        files: &paths,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: Some(&file_set),
        extension_index: None, // no extension_index — falls back to file_set
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    assert!(
        result.graph.edge_count() > 0,
        "Pipeline should resolve relative imports with file_set fallback"
    );
}

/// Verifies that the pipeline resolves imports when extension_index is provided.
#[test]
fn pipeline_with_extension_index_resolves_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/app.ts", "import { foo } from './utils';");
    fs.add_file("/project/src/utils.ts", "export const foo = 1;");
    let paths = vec![
        PathBuf::from("/project/src/app.ts"),
        PathBuf::from("/project/src/utils.ts"),
    ];

    let file_set: FxHashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let extension_index = build_extension_index(&file_set);
    let root = PathBuf::from("/project");
    let topology = WorkspaceTopology::empty();

    let input = PipelineInput {
        files: &paths,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    assert!(
        result.graph.edge_count() > 0,
        "Pipeline should resolve relative imports with extension_index"
    );
}

/// Verifies JS remap resolution through the full pipeline with extension_index.
#[test]
fn pipeline_with_extension_index_resolves_js_remap() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/app.ts", "import { bar } from './bar.js';");
    fs.add_file("/project/src/bar.ts", "export const bar = 2;");
    let paths = vec![
        PathBuf::from("/project/src/app.ts"),
        PathBuf::from("/project/src/bar.ts"),
    ];

    let file_set: FxHashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let extension_index = build_extension_index(&file_set);
    let root = PathBuf::from("/project");
    let topology = WorkspaceTopology::empty();

    let input = PipelineInput {
        files: &paths,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    assert!(
        result.graph.edge_count() > 0,
        "Pipeline should resolve .js remap imports with extension_index"
    );
}

/// Verifies directory index resolution through the full pipeline with extension_index.
#[test]
fn pipeline_with_extension_index_resolves_directory_index() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/app.ts", "import { baz } from './lib';");
    fs.add_file("/project/src/lib/index.ts", "export const baz = 3;");
    let paths = vec![
        PathBuf::from("/project/src/app.ts"),
        PathBuf::from("/project/src/lib/index.ts"),
    ];

    let file_set: FxHashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let extension_index = build_extension_index(&file_set);
    let root = PathBuf::from("/project");
    let topology = WorkspaceTopology::empty();

    let input = PipelineInput {
        files: &paths,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    assert!(
        result.graph.edge_count() > 0,
        "Pipeline should resolve directory index imports with extension_index"
    );
}

/// Verifies that bare `..` import resolves to the parent directory's index.ts.
///
/// `import { X } from '..'` must produce an edge to `../index.ts`, just like
/// `import { X } from '../index'` would.
#[test]
fn pipeline_resolves_bare_dotdot_to_parent_index() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/src/index.ts",
        "export { useSentry } from './useSentry';",
    );
    fs.add_file(
        "/project/src/useSentry.ts",
        "export const useSentry = () => {};",
    );
    fs.add_file(
        "/project/src/__tests__/test.test.ts",
        "import { useSentry } from '..';",
    );
    let paths = vec![
        PathBuf::from("/project/src/index.ts"),
        PathBuf::from("/project/src/useSentry.ts"),
        PathBuf::from("/project/src/__tests__/test.test.ts"),
    ];

    let file_set: FxHashSet<String> = vec![
        "src/index.ts".to_string(),
        "src/useSentry.ts".to_string(),
        "src/__tests__/test.test.ts".to_string(),
    ]
    .into_iter()
    .collect();
    let extension_index = build_extension_index(&file_set);
    let root = PathBuf::from("/project");
    let topology = WorkspaceTopology::empty();

    let input = PipelineInput {
        files: &paths,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    // 2 edges: test.test.ts → index.ts (from '..'), index.ts → useSentry.ts
    assert_eq!(
        result.graph.edge_count(),
        2,
        "bare '..' import must resolve to parent index.ts, producing 2 edges"
    );
}
