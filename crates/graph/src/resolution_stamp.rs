//! Stamp over every input a specifier resolution reads.
//!
//! The persistent resolution cache stores `(dir, specifier) -> target`. The
//! target also depends on configuration and on the file listing, so entries
//! are valid only while this stamp is unchanged.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::{Vfs, WorkspaceTopology};
use soll_facts::types::FactsMap;
use xxhash_rust::xxh3::{xxh3_64, Xxh3};

use crate::file_set_hash::order_independent_hash;

/// Returns true for files a resolver reads straight from disk.
fn is_resolution_config(name: &str) -> bool {
    matches!(name, "package.json" | "Cargo.toml" | "pnpm-workspace.yaml")
        || ((name.contains("tsconfig") || name.contains("jsconfig"))
            && (name.ends_with(".json") || name.ends_with(".jsonc")))
}

/// Everything the stamp is computed from.
pub struct StampInputs<'a> {
    /// Workspace root.
    pub root: &'a Path,
    /// Absolute paths of all discovered files.
    pub files: &'a [std::path::PathBuf],
    /// Root-relative file set used for extension probing, when available.
    pub file_set: Option<&'a FxHashSet<String>>,
    /// Workspace packages with their names, entries and locations.
    pub topology: &'a WorkspaceTopology,
    /// Facts of the current run, carrying the extracted alias configuration.
    pub facts: &'a FactsMap,
    /// Filesystem the config files are read from.
    pub vfs: &'a dyn Vfs,
    /// Names of the active specifier reducers, in order.
    pub reducer_names: &'a [&'a str],
    /// Compile-time source hash of soll, when cache keys are source-versioned.
    pub source_hash: Option<&'a str>,
}

/// Hashes the file listing, workspace packages, vitest alias configuration,
/// lockfile, tsconfig and package.json contents and the active reducer set.
pub fn resolution_stamp(inputs: &StampInputs<'_>) -> [u8; 8] {
    let mut hasher = Xxh3::new();

    let listing = match inputs.file_set {
        Some(set) => order_independent_hash(set),
        None => {
            let mut acc = 0u64;
            for file in inputs.files {
                if let Ok(rel) = file.strip_prefix(inputs.root) {
                    acc ^= xxh3_64(rel.to_string_lossy().as_bytes());
                }
            }
            acc.to_le_bytes()
        }
    };
    hasher.update(&listing);

    let mut packages: u64 = 0;
    for pkg in inputs.topology.packages() {
        let mut p = Xxh3::new();
        p.update(pkg.name.as_bytes());
        p.update(&[0]);
        let rel = pkg.path.strip_prefix(inputs.root).unwrap_or(&pkg.path);
        p.update(rel.to_string_lossy().as_bytes());
        p.update(&[0]);
        p.update(pkg.main_entry.as_deref().unwrap_or("").as_bytes());
        p.update(&[0]);
        p.update(pkg.source_entry.as_deref().unwrap_or("").as_bytes());
        packages = packages.wrapping_add(p.digest());
    }
    hasher.update(&packages.to_le_bytes());

    let config_files: Vec<&std::path::PathBuf> = inputs
        .files
        .iter()
        .filter(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_resolution_config)
        })
        .collect();
    let hash_config = |file: &&std::path::PathBuf| -> u64 {
        let rel = file.strip_prefix(inputs.root).unwrap_or(file);
        let mut c = Xxh3::new();
        c.update(rel.to_string_lossy().as_bytes());
        c.update(&[0]);
        if let Ok(content) = inputs.vfs.read(file) {
            c.update(&content);
        }
        c.digest()
    };
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let configs: u64 = if config_files.len() < 16 || workers == 1 {
        config_files
            .iter()
            .fold(0u64, |acc, f| acc.wrapping_add(hash_config(f)))
    } else {
        let chunk = config_files.len().div_ceil(workers);
        std::thread::scope(|scope| {
            let handles: Vec<_> = config_files
                .chunks(chunk)
                .map(|part| {
                    scope.spawn(|| {
                        part.iter()
                            .fold(0u64, |acc, f| acc.wrapping_add(hash_config(f)))
                    })
                })
                .collect();
            handles
                .into_iter()
                .fold(0u64, |acc, h| acc.wrapping_add(h.join().unwrap_or(0)))
        })
    };
    hasher.update(&configs.to_le_bytes());

    let mut aliases: u64 = 0;
    for (_fid, fact) in inputs.facts.iter() {
        for entry in fact.annotations.raw_entries() {
            if entry.key == soll_facts::custom::vitest_config::VITEST_CONFIG.name {
                let mut a = Xxh3::new();
                a.update(fact.path.as_str().as_bytes());
                a.update(&[0]);
                a.update(&entry.value);
                aliases = aliases.wrapping_add(a.digest());
            }
        }
    }
    hasher.update(&aliases.to_le_bytes());

    if inputs.reducer_names.contains(&"PackageManager") {
        if let Some(lock) = soll_resolver::lockfile::lockfile_content_hash(inputs.root, inputs.vfs)
        {
            hasher.update(&lock);
        }
    }
    for name in inputs.reducer_names {
        hasher.update(name.as_bytes());
        hasher.update(&[0]);
    }
    if let Some(hash) = inputs.source_hash {
        hasher.update(hash.as_bytes());
    }

    hasher.digest().to_le_bytes()
}
