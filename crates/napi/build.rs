extern crate napi_build;

use std::path::{Path, PathBuf};

fn main() {
    napi_build::setup();
    // Allow undefined napi FFI symbols when linking test binaries on macOS.
    // The _napi_* symbols are provided by the Node.js runtime at runtime,
    // so they're legitimately absent during cargo test linking.
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rustc-link-arg-tests=-undefined");
        println!("cargo:rustc-link-arg-tests=dynamic_lookup");
    }

    // Compute SOLL_SOURCE_HASH — same logic as crates/cli/build.rs.
    // Both CLI and NAPI must produce the same hash so graph cache manifests
    // written by one are usable by the other.
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root must exist")
        .to_path_buf();

    let mut hasher_input = Vec::new();

    let lockfile_path = workspace_root.join("Cargo.lock");
    if let Ok(content) = std::fs::read(&lockfile_path) {
        hasher_input.extend_from_slice(&content);
    }
    hasher_input.push(0);

    let crates_dir = workspace_root.join("crates");
    let mut source_files = Vec::new();
    collect_rs_files(&crates_dir, &mut source_files);
    source_files.sort();

    for path in &source_files {
        if let Ok(content) = std::fs::read(path) {
            hasher_input.extend_from_slice(path.to_string_lossy().as_bytes());
            hasher_input.push(0);
            hasher_input.extend_from_slice(&content);
            hasher_input.push(0);
        }
    }

    let hash = fnv1a_64(&hasher_input);
    let hex = format!("{:016x}", hash);
    println!("cargo:rustc-env=SOLL_SOURCE_HASH={hex}");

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
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            if path.file_name().is_some_and(|n| n == "build.rs") {
                continue;
            }
            out.push(path);
        }
    }
}

/// FNV-1a 64-bit hash — same as crates/cli/build.rs uses.
fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
