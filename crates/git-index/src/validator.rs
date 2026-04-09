//! Cache validation against the Git index.
//!
//! `CacheValidator` compares a set of cached file stats against the current
//! state of the Git index to decide which entries are stale.  The actual
//! implementation lives in a later task; this stub establishes the public
//! surface so other crates can depend on the type without pulling in
//! unfinished logic.

/// Validates a filescope parse cache against a `GitIndex` snapshot.
///
/// Usage pattern:
/// 1. Load `.git/index` with `GitIndex::parse`.
/// 2. Construct a `CacheValidator` (future API).
/// 3. Call `is_stale(path)` to check individual entries.
///
/// The validator is intentionally stateless in this iteration; state will be
/// added when the full invalidation pipeline is wired up.
pub struct CacheValidator;
