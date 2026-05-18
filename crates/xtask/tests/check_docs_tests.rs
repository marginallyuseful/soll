//! SEG-024 doc consistency: enforce that the post-cut codebase no longer
//! references the legacy redb-backed BlobStore by symbol or filename.
//!
//! The test greps the live tree for any of `RedbBlobStore`, `redb::`, or
//! `blobs.redb` and fails if any match appears outside the allow-listed
//! historical paths (`docs/spikes/**`, `docs/plans/**`, `docs/briefs/**`,
//! `docs/superpowers/plans/**`, this test file itself, and the segment
//! store's own deep-dive doc which references the legacy name in prose).
//!
//! Why this lives in `xtask/tests`: it's a doc/source consistency check
//! that does not depend on any production crate, and xtask is where soll
//! collects its workspace-level lints.

use std::path::{Path, PathBuf};

/// Walk `dir` recursively and append every file path to `out`. Skips
/// `target/`, `node_modules/`, `.git/`, and other build artifacts.
fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = match path.file_name().and_then(|s| s.to_str()) {
            Some(n) => n,
            None => continue,
        };
        // Skip noisy directories and version-control internals.
        if path.is_dir() {
            if matches!(
                name,
                "target" | "node_modules" | ".git" | "dist" | ".pi" | "__pycache__"
            ) || name.starts_with('.')
            {
                continue;
            }
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Path patterns under which legacy references are allowed (historical
/// design docs, completed plans, the spike snapshot, and this test itself).
fn is_allow_listed(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.contains("/docs/spikes/")
        || s.contains("/docs/plans/")
        || s.contains("/docs/briefs/")
        || s.contains("/docs/superpowers/plans/")
        || s.ends_with("crates/xtask/tests/check_docs_tests.rs")
        || s.ends_with("docs/context/blob-store.md")
        || s.ends_with("crates/store/README.md")
        || s.ends_with("docs/tech-strategy.md")
        || s.contains("/target/")
}

fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR for xtask is `<root>/crates/xtask`.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root resolvable from CARGO_MANIFEST_DIR")
        .to_path_buf()
}

#[test]
fn no_redb_references_outside_history() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_files(&root, &mut files);

    let needles = ["RedbBlobStore", "redb::", "blobs.redb"];
    let mut violations: Vec<(PathBuf, &'static str, usize)> = Vec::new();

    for path in &files {
        if is_allow_listed(path) {
            continue;
        }
        // Skip binary and large non-text files cheaply by extension. We
        // are interested in .rs, .md, .toml, .json, .txt, .yml/.yaml, .ts.
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !matches!(
            ext,
            "rs" | "md" | "toml" | "json" | "txt" | "yml" | "yaml" | "ts" | "tsx" | "js"
        ) {
            continue;
        }
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        for needle in &needles {
            if let Some(byte_idx) = content.find(needle) {
                // Compute 1-based line number for the diagnostic.
                let line = content[..byte_idx].matches('\n').count() + 1;
                violations.push((path.clone(), needle, line));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "SEG-024 doc-cut violation: legacy redb references must not appear outside docs/spikes, docs/briefs, docs/plans, or docs/superpowers/plans.\nViolations:\n{}",
        violations
            .iter()
            .map(|(p, n, l)| format!("  {}:{l}  matches `{n}`", p.display()))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
