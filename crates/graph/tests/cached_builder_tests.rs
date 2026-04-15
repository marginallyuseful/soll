//! Tests for CachedGraphBuilder — verifies the shared cached build path.

use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::MemoryFs;
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;

#[test]
fn build_with_memory_fs_and_no_cache() {
    let root = Path::new("/test-repo");
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/test-repo/src/index.ts",
        "import { foo } from './foo';\nexport const bar = foo;",
    );
    fs.add_file("/test-repo/src/foo.ts", "export const foo = 42;");

    let files = vec![root.join("src/index.ts"), root.join("src/foo.ts")];

    let config = SollConfig::default();
    let mut reducer_cache = ReducerCache::new();

    let result = CachedGraphBuilder::new(root, config)
        .with_files(files)
        .build(&fs, &mut reducer_cache)
        .expect("build should succeed");

    assert!(
        result.result.graph.node_count() >= 2,
        "should have at least 2 nodes"
    );
    assert!(!result.file_set.is_empty(), "file_set should be populated");
    assert_eq!(result.root, root.to_path_buf());
}
