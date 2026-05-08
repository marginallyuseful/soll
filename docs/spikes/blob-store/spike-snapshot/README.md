# Spike snapshot

Verbatim copy of `/tmp/soll-blob-spike/` at the time `findings.md` was written.

These files are NOT compiled by the workspace — they are design artefacts referenced
from `../findings.md`. To re-run:

```bash
mkdir -p /tmp/soll-blob-spike/src/bin
cp lib.rs segment.rs compactor.rs /tmp/soll-blob-spike/src/
cp loose_concurrency.rs            /tmp/soll-blob-spike/src/bin/concurrency.rs
cp seg_concurrency.rs              /tmp/soll-blob-spike/src/bin/seg_concurrency.rs
cp microbench_loose_vs_redb.rs     /tmp/soll-blob-spike/src/bin/microbench.rs
cp microbench_loose_breakdown.rs   /tmp/soll-blob-spike/src/bin/microbench2.rs
cp microbench_segment.rs           /tmp/soll-blob-spike/src/bin/microbench3.rs
cp microbench_segment_scaling.rs   /tmp/soll-blob-spike/src/bin/microbench4.rs
cp microbench_compaction.rs        /tmp/soll-blob-spike/src/bin/microbench5.rs
cp microbench_flush_granularity.rs /tmp/soll-blob-spike/src/bin/microbench6.rs
cp microbench_inproc_contention.rs /tmp/soll-blob-spike/src/bin/microbench7.rs
cp compact_race.rs                 /tmp/soll-blob-spike/src/bin/compact_race.rs
cp compact_stale_lock.rs           /tmp/soll-blob-spike/src/bin/compact_stale_lock.rs
cp compact_with_reader.rs          /tmp/soll-blob-spike/src/bin/compact_with_reader.rs
cp compact_kill.rs                 /tmp/soll-blob-spike/src/bin/compact_kill.rs
cp compact_auto.rs                 /tmp/soll-blob-spike/src/bin/compact_auto.rs
cp gix_eval.rs                     /tmp/soll-blob-spike/src/bin/gix_eval.rs
cp Cargo.toml                      /tmp/soll-blob-spike/

cd /tmp/soll-blob-spike
# Microbenches
cargo run --release --bin microbench3
cargo run --release --bin microbench4
cargo run --release --bin microbench5
cargo run --release --bin microbench6
cargo run --release --bin microbench7
# Concurrency / correctness
cargo run --release --bin seg-concurrency -- driver
# Compaction scenarios
cargo run --release --bin compact-race -- driver
cargo run --release --bin compact-stale-lock
cargo run --release --bin compact-with-reader -- driver
cargo run --release --bin compact-kill -- driver
cargo run --release --bin compact-auto
# gix evaluation (optional)
cargo run --release --bin gix-eval --features gix-eval
```

## What each file demonstrates

### Core
- `lib.rs` — module wiring
- `segment.rs` — segment file format + `SegmentStore` (open, get, put, flush, reprepare, list_segments, compact_segments_to)
- `compactor.rs` — PID-aware advisory lock, sweep_stale_temps, compact_with_lock, maybe_compact

### Microbenches
- `microbench_loose_vs_redb.rs` — initial loose-vs-redb showdown (loose loses)
- `microbench_loose_breakdown.rs` — where loose-write time goes; introduces single-packfile alternative
- `microbench_segment.rs` — SegmentStore beats redb on writes (5×) and reads (4×)
- `microbench_segment_scaling.rs` — open + warm-get scaling with segment count (1 → 256)
- `microbench_compaction.rs` — compaction throughput (5k → 80k entries)
- `microbench_flush_granularity.rs` — same total work, 1 vs 1000 flushes
- `microbench_inproc_contention.rs` — Mutex<pending> contention across 1–16 rayon threads

### Multi-process correctness
- `loose_concurrency.rs` — 4 distinct + 4 overlap writers + 4 readers against loose store
- `seg_concurrency.rs` — same harness against SegmentStore

### Compaction scenarios
- `compact_race.rs` — 8 processes racing for the lock
- `compact_stale_lock.rs` — recovery after holder is SIGKILL'd
- `compact_with_reader.rs` — reader's mmap survives unlink during compaction
- `compact_kill.rs` — SIGKILL mid-compaction; next compactor cleans up
- `compact_auto.rs` — auto-trigger at threshold=16 across 200 flushes

### gix evaluation
- `gix_eval.rs` — probes gix-tempfile, gix-lock, gix-hash, gix-pack against our shape
