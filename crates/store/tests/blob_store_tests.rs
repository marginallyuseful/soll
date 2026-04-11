use filescope_store::blob_store::RedbBlobStore;
use filescope_store::traits::BlobCache;
use filescope_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use tempfile::TempDir;

fn make_fact(content_hash: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: String::new(),
        content_hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

#[test]
fn put_get_round_trip() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    let fact = make_fact([0x01; 8]);
    store.put(&fact);
    store.flush().unwrap();
    let retrieved = store.get(&[0x01; 8]).unwrap();
    assert_eq!(retrieved.content_hash, [0x01; 8]);
    assert_eq!(retrieved.collector_fingerprint, [0xAA; 8]);
}

#[test]
fn get_missing_returns_none() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    assert!(store.get(&[0xFF; 8]).is_none());
}

#[test]
fn duplicate_put_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    let fact = make_fact([0x01; 8]);
    store.put(&fact);
    store.put(&fact);
    store.flush().unwrap();
    assert!(store.get(&[0x01; 8]).is_some());
}

#[test]
fn persists_across_reopen() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("blobs.redb");
    {
        let store = RedbBlobStore::open(path.clone()).unwrap();
        store.put(&make_fact([0x42; 8]));
        store.flush().unwrap();
    }
    let store = RedbBlobStore::open(path).unwrap();
    let retrieved = store.get(&[0x42; 8]).unwrap();
    assert_eq!(retrieved.content_hash, [0x42; 8]);
}

#[test]
fn flush_without_puts_is_noop() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    store.flush().unwrap();
}
