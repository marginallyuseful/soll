//! Input hash computation for generated file freshness detection.
//!
//! The input hash is a single xxHash3-64 digest that captures everything a
//! code-generation step depends on: the content of every transitive source
//! file, every external dependency's composite hash, and the plugin config.
//!
//! A change to any of those inputs produces a different hash, so comparing the
//! stored hash in a `@soll-generated` header against a freshly computed one is
//! enough to decide whether the generated file is stale.

use xxhash_rust::xxh3::xxh3_64;

/// Compute a single 64-bit input hash that summarises all sources a generated
/// file depends on.
///
/// # Why this function exists
///
/// The enrichment reducer needs a deterministic, order-independent fingerprint
/// of the full transitive input set for a generated file so it can answer
/// "is this file stale?" without re-running the generator. This function
/// provides that fingerprint.
///
/// # Arguments
///
/// - `source_files`: pairs of `(root_relative_path, content_hash_bytes)` where
///   `content_hash_bytes` is an 8-byte xxHash3-64 digest of the file's content.
/// - `external_deps`: pairs of `(package_name, composite_hash_bytes)` where
///   `composite_hash_bytes` is a 32-byte BLAKE3 digest that covers all files
///   contributed by that package.
/// - `config_hash`: xxHash3-64 of the plugin config section, serialised to a
///   canonical form upstream. A config change alone must invalidate the output.
///
/// # Returns
///
/// A 16-character lowercase hexadecimal string — the final xxHash3-64 digest.
///
/// # Algorithm
///
/// 1. Sort `source_files` by path lexicographically.
/// 2. For each entry: append `path_bytes + NUL + content_hash_bytes` to a
///    byte buffer.
/// 3. Sort `external_deps` by package name lexicographically.
/// 4. For each entry: append `name_bytes + NUL + composite_hash_bytes`.
/// 5. Append `config_hash` as 8 little-endian bytes.
/// 6. Return `format!("{:016x}", xxh3_64(&buffer))`.
///
/// The NUL separators prevent trivial collisions between a path whose suffix
/// matches the hash bytes of the next entry.
pub fn compute_input_hash(
    source_files: &[(&str, [u8; 8])],
    external_deps: &[(&str, [u8; 32])],
    config_hash: u64,
) -> String {
    // Collect and sort source files by path so insertion order does not affect
    // the result. We avoid cloning by working with indices.
    let mut sorted_files: Vec<usize> = (0..source_files.len()).collect();
    sorted_files.sort_by_key(|&i| source_files[i].0);

    let mut sorted_deps: Vec<usize> = (0..external_deps.len()).collect();
    sorted_deps.sort_by_key(|&i| external_deps[i].0);

    // Pre-size the buffer to reduce reallocations.  Each source file entry is
    // `path_len + 1 (NUL) + 8 (hash)`, each dep entry is
    // `name_len + 1 + 32 (hash)`, plus 8 bytes for config_hash.
    let estimated_cap = source_files
        .iter()
        .map(|(p, _)| p.len() + 9)
        .sum::<usize>()
        + external_deps
            .iter()
            .map(|(n, _)| n.len() + 33)
            .sum::<usize>()
        + 8;

    let mut buf: Vec<u8> = Vec::with_capacity(estimated_cap);

    for &i in &sorted_files {
        let (path, hash_bytes) = &source_files[i];
        buf.extend_from_slice(path.as_bytes());
        buf.push(0u8);
        buf.extend_from_slice(hash_bytes);
    }

    for &i in &sorted_deps {
        let (name, hash_bytes) = &external_deps[i];
        buf.extend_from_slice(name.as_bytes());
        buf.push(0u8);
        buf.extend_from_slice(hash_bytes);
    }

    buf.extend_from_slice(&config_hash.to_le_bytes());

    format!("{:016x}", xxh3_64(&buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_hash_empty_inputs() {
        let hash = compute_input_hash(&[], &[], 0);
        assert_eq!(hash.len(), 16);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn input_hash_deterministic() {
        let files = vec![("src/a.ts", [1u8; 8]), ("src/b.ts", [2u8; 8])];
        let h1 = compute_input_hash(&files, &[], 42);
        let h2 = compute_input_hash(&files, &[], 42);
        assert_eq!(h1, h2);
    }

    #[test]
    fn input_hash_order_independent_of_insertion() {
        let files_a = vec![("src/b.ts", [2u8; 8]), ("src/a.ts", [1u8; 8])];
        let files_b = vec![("src/a.ts", [1u8; 8]), ("src/b.ts", [2u8; 8])];
        let h1 = compute_input_hash(&files_a, &[], 0);
        let h2 = compute_input_hash(&files_b, &[], 0);
        assert_eq!(h1, h2);
    }

    #[test]
    fn input_hash_different_content_different_hash() {
        let files_a = vec![("src/a.ts", [1u8; 8])];
        let files_b = vec![("src/a.ts", [2u8; 8])];
        let h1 = compute_input_hash(&files_a, &[], 0);
        let h2 = compute_input_hash(&files_b, &[], 0);
        assert_ne!(h1, h2);
    }

    #[test]
    fn input_hash_with_external_deps() {
        let files = vec![("src/a.ts", [1u8; 8])];
        let deps = vec![("lodash", [3u8; 32])];
        let h1 = compute_input_hash(&files, &deps, 0);
        let h2 = compute_input_hash(&files, &[], 0);
        assert_ne!(h1, h2);
    }

    #[test]
    fn input_hash_config_change_invalidates() {
        let files = vec![("src/a.ts", [1u8; 8])];
        let h1 = compute_input_hash(&files, &[], 100);
        let h2 = compute_input_hash(&files, &[], 200);
        assert_ne!(h1, h2);
    }
}
