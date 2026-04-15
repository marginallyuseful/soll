//! Order-independent hash of a file set.
//!
//! Produces a deterministic 8-byte hash of a set of file paths without
//! sorting. Uses XOR of per-path xxh3 hashes — commutative, so insertion
//! order does not matter. Detects add/remove/rename.

use rustc_hash::FxHashSet;
use xxhash_rust::xxh3::xxh3_64;

/// Computes an order-independent 8-byte hash of the file set.
///
/// XORs the xxh3 hash of each path. This is O(n) without sorting (vs
/// O(n log n) for sort-then-hash) and produces a different result when
/// any file is added, removed, or renamed.
pub fn order_independent_hash(file_set: &FxHashSet<String>) -> [u8; 8] {
    let mut acc: u64 = 0;
    for path in file_set {
        acc ^= xxh3_64(path.as_bytes());
    }
    acc.to_le_bytes()
}
