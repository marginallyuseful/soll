use std::path::PathBuf;

use filescope_core::WorkspaceTopology;
use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::TopologyCacheFile;

#[test]
fn topology_cache_round_trip_memory() {
    let cache = MemoryFactsCache::new();
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), vec![]);
    let data = TopologyCacheFile {
        invalidation_key: [99u8; 8],
        topology,
    };
    cache.store_topology_cache(&data);
    let loaded = cache.load_topology_cache().unwrap();
    assert_eq!(loaded.invalidation_key, [99u8; 8]);
    assert_eq!(loaded.topology.len(), 0);
}

#[test]
fn topology_cache_returns_none_when_empty() {
    let cache = MemoryFactsCache::new();
    assert!(cache.load_topology_cache().is_none());
}

#[test]
fn topology_cache_flat_file_round_trip() {
    use filescope_store::flat_file::FlatFileCache;
    use filescope_store::types::CACHE_SCHEMA_VERSION;
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp);

    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), vec![]);
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.store_topology_cache(&TopologyCacheFile {
            invalidation_key: [88u8; 8],
            topology: topology.clone(),
        });
        cache.flush(None);
    }
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let loaded = cache.load_topology_cache().unwrap();
        assert_eq!(loaded.invalidation_key, [88u8; 8]);
        assert_eq!(loaded.topology.len(), 0);
    }
}
