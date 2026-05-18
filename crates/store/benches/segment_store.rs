//! Criterion benches for the segment-blob store.
//!
//! Replaces the spike-era microbenches with production-shaped measurements
//! against the same code path used by GitCache / BlobCache.
//!
//! Groups:
//! - `bulk_write_5k`        — 5_000 keys flushed as one segment.
//! - `random_get_warm/{N}`  — point lookups over a store with N segments.
//! - `iter_all_keys_50k`    — full key-space enumeration (GC scan shape).
//! - `compaction_50k`       — single compact pass over 16 segments × 3125 keys.
//! - `cold_open/{N}`        — open(...) cost for an existing N-segment store.

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use std::sync::Arc;
use tempfile::TempDir;

fn make_fact(i: u64) -> CachedFileFact {
    CachedFileFact {
        path: format!("k/{i:016x}.ts"),
        content_hash: i.to_le_bytes(),
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

fn seed_one_segment(n: u64) -> (TempDir, Arc<SegmentStore>) {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();
    for i in 0..n {
        BlobCache::put(&*store, &make_fact(i));
    }
    BlobCache::flush(&*store).unwrap();
    (tmp, store)
}

fn seed_n_segments(segments: u64, per_seg: u64) -> TempDir {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();
    for s in 0..segments {
        for i in 0..per_seg {
            let key_idx = s * per_seg + i;
            BlobCache::put(&*store, &make_fact(key_idx));
        }
        BlobCache::flush(&*store).unwrap();
    }
    store.join_compactor();
    drop(store);
    tmp
}

fn bench_bulk_write_5k(c: &mut Criterion) {
    let mut group = c.benchmark_group("bulk_write_5k");
    group.throughput(Throughput::Elements(5_000));
    group.bench_function("flush_one_segment", |b| {
        b.iter_with_setup(
            || TempDir::new().unwrap(),
            |tmp| {
                let store = SegmentStore::open(tmp.path()).unwrap();
                for i in 0..5_000u64 {
                    BlobCache::put(&*store, &make_fact(i));
                }
                BlobCache::flush(&*store).unwrap();
            },
        );
    });
    group.finish();
}

fn bench_random_get_warm(c: &mut Criterion) {
    let mut group = c.benchmark_group("random_get_warm");
    let configs: [u64; 4] = [1, 16, 64, 256];
    for &segments in &configs {
        let per_seg = 64u64;
        let dir = seed_n_segments(segments, per_seg);
        let store = SegmentStore::open(dir.path()).unwrap();
        let total = segments * per_seg;
        group.throughput(Throughput::Elements(1));
        group.bench_with_input(BenchmarkId::from_parameter(segments), &segments, |b, _| {
            let mut i: u64 = 0;
            b.iter(|| {
                i = i.wrapping_mul(6364136223846793005).wrapping_add(1);
                let idx = i % total;
                std::hint::black_box(BlobCache::get(&*store, &idx.to_le_bytes()))
            });
        });
        drop(store);
        drop(dir);
    }
    group.finish();
}

fn bench_iter_all_keys_50k(c: &mut Criterion) {
    let mut group = c.benchmark_group("iter_all_keys_50k");
    let (_dir, store) = seed_one_segment(50_000);
    group.throughput(Throughput::Elements(50_000));
    group.bench_function("scan", |b| {
        b.iter(|| std::hint::black_box(store.iter_all_keys()));
    });
    group.finish();
}

fn bench_compaction_50k(c: &mut Criterion) {
    let mut group = c.benchmark_group("compaction_50k");
    group.throughput(Throughput::Elements(50_000));
    group.bench_function("compact_16_segments_x_3125_keys", |b| {
        b.iter_with_setup(
            || seed_n_segments(16, 3_125),
            |dir| {
                let store = SegmentStore::open(dir.path()).unwrap();
                let _ = compact_with_lock(&store).unwrap();
            },
        );
    });
    group.finish();
}

fn bench_cold_open(c: &mut Criterion) {
    let mut group = c.benchmark_group("cold_open");
    let configs: [u64; 4] = [1, 16, 64, 256];
    for &segments in &configs {
        let per_seg = 64u64;
        let dir = seed_n_segments(segments, per_seg);
        group.bench_with_input(BenchmarkId::from_parameter(segments), &segments, |b, _| {
            b.iter(|| {
                let store = SegmentStore::open(dir.path()).unwrap();
                std::hint::black_box(&store);
            });
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_bulk_write_5k,
    bench_random_get_warm,
    bench_iter_all_keys_50k,
    bench_compaction_50k,
    bench_cold_open,
);
criterion_main!(benches);
