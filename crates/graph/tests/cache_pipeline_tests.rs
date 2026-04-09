//! Tests for FactsCache integration with the FactsPipelineBuilder pipeline.
//!
//! Verifies that cache stats flow through BuildTiming and that a second build
//! against the same files produces cache hits instead of full parses.

mod cache_pipeline {
    use std::path::Path;
    use std::sync::Arc;

    use filescope_core::{MemoryFs, WorkspaceTopology};
    use filescope_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
    use filescope_graph::reducer::cache::ReducerCache;
    use filescope_store::memory::MemoryFactsCache;

    /// First build with a MemoryFactsCache should report cache misses for every
    /// file (no prior cache entries exist).
    #[test]
    fn first_build_reports_cache_misses() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/a.ts", "export const a = 1;");
        fs.add_file("/p/src/b.ts", "import { a } from './a';");
        let topology = WorkspaceTopology::empty();

        let cache = Arc::new(MemoryFactsCache::new());
        let files = vec!["/p/src/a.ts".into(), "/p/src/b.ts".into()];
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            git_unchanged: None,
        };
        let (_result, timing) = FactsPipelineBuilder::new()
            .with_cache(cache)
            .build(&input, &mut ReducerCache::new());

        assert!(
            timing.cache_misses > 0,
            "first build must report cache misses, got {}",
            timing.cache_misses
        );
        assert_eq!(
            timing.cache_tier1_hits, 0,
            "first build must have zero tier-1 hits"
        );
    }

    /// Second build against the same files (with no git_unchanged) should
    /// produce tier-2 cache hits via content-hash matching.
    #[test]
    fn second_build_reports_cache_hits() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/a.ts", "export const a = 1;");
        fs.add_file("/p/src/b.ts", "import { a } from './a';");
        let topology = WorkspaceTopology::empty();

        let cache = Arc::new(MemoryFactsCache::new());

        let files = vec!["/p/src/a.ts".into(), "/p/src/b.ts".into()];
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            git_unchanged: None,
        };

        // First build: populates the cache.
        let _ = FactsPipelineBuilder::new()
            .with_cache(cache.clone())
            .build(&input, &mut ReducerCache::new());

        // Second build: same files, same content — should get tier-2 hits.
        let (_result, timing) = FactsPipelineBuilder::new()
            .with_cache(cache)
            .build(&input, &mut ReducerCache::new());

        assert!(
            timing.cache_tier2_hits > 0,
            "second build must report tier-2 cache hits, got {}",
            timing.cache_tier2_hits
        );
    }

    /// Building without a cache should report all cache stats as zero.
    #[test]
    fn build_without_cache_reports_zero_stats() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/a.ts", "export const a = 1;");
        let topology = WorkspaceTopology::empty();

        let files = vec!["/p/src/a.ts".into()];
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            git_unchanged: None,
        };
        let (_result, timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

        assert_eq!(timing.cache_tier1_hits, 0);
        assert_eq!(timing.cache_tier2_hits, 0);
        assert_eq!(timing.cache_misses, 0);
        assert_eq!(timing.cache_read_us, 0);
        assert_eq!(timing.cache_write_us, 0);
    }

    /// Second build with git_unchanged covering all files should produce
    /// tier-1 hits (path-only lookups, no VFS read).
    #[test]
    fn tier1_hits_with_git_unchanged() {
        use rustc_hash::FxHashSet;
        use std::path::PathBuf;

        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/a.ts", "export const a = 1;");
        let topology = WorkspaceTopology::empty();

        let cache = Arc::new(MemoryFactsCache::new());

        let files = vec!["/p/src/a.ts".into()];
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            git_unchanged: None,
        };

        // First build: populates cache.
        let _ = FactsPipelineBuilder::new()
            .with_cache(cache.clone())
            .build(&input, &mut ReducerCache::new());

        // Build git_unchanged set containing a.ts.
        let mut unchanged: FxHashSet<PathBuf> =
            FxHashSet::with_capacity_and_hasher(1, Default::default());
        unchanged.insert(PathBuf::from("/p/src/a.ts"));

        // Second build with git_unchanged — should get tier-1 hit.
        let input2 = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            git_unchanged: Some(&unchanged),
        };
        let (_result, timing) = FactsPipelineBuilder::new()
            .with_cache(cache)
            .build(&input2, &mut ReducerCache::new());

        assert!(
            timing.cache_tier1_hits > 0,
            "second build with git_unchanged must report tier-1 hits, got {}",
            timing.cache_tier1_hits
        );
    }
}
