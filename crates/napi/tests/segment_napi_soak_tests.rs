//! SEG-022 napi soak: 100+ rebuilds in one process should keep the on-disk
//! segment count bounded by COMPACT_THRESHOLD.
//!
//! Why this matters: long-lived napi processes are the worst case for the
//! segment store. Each rebuild that produces a new `content_hash` lands a
//! blob in the cache, which (via BlobCache::flush) lands as a new segment
//! file. Without the SEG-010 auto-compactor + SEG-013 reprepare hook, a
//! daemon-style consumer would grow segments without bound and eventually
//! exhaust mmap quotas.
//!
//! This soak exercises the steady-state contract:
//! - 120 iterations × one mutated file each → ~120 fresh content_hashes →
//!   ~120 segment writes.
//! - After dropping SollInner (which drops `Arc<GitCache>` → drops
//!   `Arc<SegmentStore>` → joins the background compactor), the on-disk
//!   segment count must be ≤ COMPACT_THRESHOLD.

use soll_core::vfs::OsFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use soll_store::segment::store::COMPACT_THRESHOLD;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn count_segments(packs: &Path) -> usize {
    std::fs::read_dir(packs)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|ex| ex == "seg"))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn soak_one_hundred_rebuilds_in_one_process_keeps_segments_bounded() {
    // Build a small workspace. 12 source files is enough to exercise the
    // discovery + topology + facts pipeline; bumping to 50 (as the plan
    // suggested) would multiply test time without adding new coverage.
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    for i in 0..12 {
        std::fs::write(
            src.join(format!("f{i:02}.ts")),
            format!("export const v{i} = {i};\n"),
        )
        .unwrap();
    }
    // index.ts imports them so the graph isn't trivial.
    let imports: String = (0..12)
        .map(|i| format!("import {{ v{i} }} from './src/f{i:02}';"))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(root.join("index.ts"), format!("{imports}\nexport {{}};\n")).unwrap();

    // Git init so GitCache::open succeeds and segment store is wired in.
    git(root, &["init", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "init"]);

    // Initial build.
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: vec![],
        base_ref: None,
        config: None,
    };
    let (mut soll, _result) = SollInner::build(input, &OsFs);

    let target = src.join("f00.ts");
    for iter in 0..120 {
        // Mutate one file so the content_hash changes and the cache layer
        // has fresh work to do on every iteration.
        std::fs::write(&target, format!("export const v0 = {iter};\n")).unwrap();
        let _ = soll.rebuild(vec![target.clone()], &OsFs);
    }

    // Drop the SollInner — its Arc<GitCache> count goes to 0, GitCache
    // drops, the inner Arc<SegmentStore> count goes to 0, SegmentStore
    // drops, and SegmentStore::drop calls join_compactor() so we observe
    // a stable on-disk state below.
    drop(soll);

    let packs = root.join(".git").join("soll").join("packs");
    assert!(
        packs.is_dir(),
        "expected .git/soll/packs/ to exist at {}",
        packs.display()
    );
    let final_count = count_segments(&packs);

    assert!(
        final_count <= COMPACT_THRESHOLD,
        "after 120 rebuilds, segment count must be bounded by COMPACT_THRESHOLD ({COMPACT_THRESHOLD}); got {final_count}"
    );
}
