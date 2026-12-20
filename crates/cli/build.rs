//! Build script for soll-cli.
//!
//! Computes a content hash of all soll source files and Cargo.lock at compile
//! time. This hash is embedded in the binary as `SOLL_SOURCE_HASH` and used
//! to invalidate the graph cache when the soll binary changes — ensuring that
//! new parser capabilities (like added language support) trigger a cache rebuild.

use std::path::{Path, PathBuf};

fn main() {
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root must exist")
        .to_path_buf();

    let mut hasher_input = Vec::new();

    // Hash Cargo.lock (captures all dependency versions).
    let lockfile_path = workspace_root.join("Cargo.lock");
    if let Ok(content) = std::fs::read(&lockfile_path) {
        hasher_input.extend_from_slice(&content);
    }
    hasher_input.push(0);

    // Hash all Rust source files under crates/.
    let crates_dir = workspace_root.join("crates");
    let mut source_files = Vec::new();
    collect_rs_files(&crates_dir, &mut source_files);
    source_files.sort(); // deterministic order

    for path in &source_files {
        if let Ok(content) = std::fs::read(path) {
            hasher_input.extend_from_slice(path.to_string_lossy().as_bytes());
            hasher_input.push(0);
            hasher_input.extend_from_slice(&content);
            hasher_input.push(0);
        }
    }

    // Compute xxHash3-64 of all inputs.
    let hash = xxh3_hash(&hasher_input);
    let hex = format!("{:016x}", hash);

    println!("cargo:rustc-env=SOLL_SOURCE_HASH={hex}");

    // Re-run if any source file changes.
    println!("cargo:rerun-if-changed={}", lockfile_path.display());
    for dir in watched_dirs(&source_files) {
        println!("cargo:rerun-if-changed={}", dir.display());
    }
}

fn watched_dirs(source_files: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = source_files
        .iter()
        .filter_map(|path| path.parent().map(Path::to_path_buf))
        .collect();
    dirs.sort();
    dirs.dedup();
    let mut watched: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if watched.last().is_some_and(|kept| dir.starts_with(kept)) {
            continue;
        }
        watched.push(dir);
    }
    watched
}

/// Recursively collects all `.rs` files under `dir`, skipping `build.rs` files.
fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Skip target directories.
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            // Skip build.rs to avoid circular rebuild triggers.
            if path.file_name().is_some_and(|n| n == "build.rs") {
                continue;
            }
            out.push(path);
        }
    }
}

/// Minimal xxHash3-64 implementation for the build script.
///
/// Uses FNV-1a as a simpler alternative since we can't depend on xxhash-rust
/// in a build script without adding it as a build-dependency.
fn xxh3_hash(data: &[u8]) -> u64 {
    // FNV-1a 64-bit — good enough for cache invalidation.
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
