//! Binary parser for the Git index (`.git/index`) file.
//!
//! Git stores its index in a compact binary format documented at
//! <https://git-scm.com/docs/index-format>.  This module handles v2, v3, and v4
//! without shelling out to `git`, enabling sub-millisecond cache invalidation.
//!
//! # Entry layout (v2/v3)
//!
//! ```text
//! [40 bytes stat]  [20 bytes OID]  [2 bytes flags]  [optional 2 bytes ext-flags (v3)]
//! [NUL-terminated path]  [padding to 8-byte boundary from entry start]
//! ```
//!
//! # Entry layout (v4)
//!
//! Same header and fixed fields, but paths are prefix-compressed.  A varint
//! `strip_len` says how many bytes to remove from the *end* of the previous
//! path; the remaining suffix follows as a NUL-terminated byte string.

use bstr::BString;

// ── Public types ──────────────────────────────────────────────────────────────

/// Stat fields extracted from a Git index entry.
///
/// Mirrors the subset of `struct stat` that git tracks: mtime (seconds +
/// nanoseconds) and file size.  Used by `CacheValidator` to decide whether a
/// cached parse result is still valid without re-hashing the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexStat {
    /// Modification time — whole seconds (Unix epoch).
    pub mtime_sec: u32,
    /// Modification time — nanosecond fraction.
    pub mtime_nsec: u32,
    /// File size in bytes as recorded at `git add` time.
    pub size: u32,
}

impl IndexStat {
    /// Returns `true` when `meta` is consistent with this stat snapshot.
    ///
    /// Two conditions must hold simultaneously:
    /// 1. `meta.len()` matches `self.size`.
    /// 2. The mtime matches: if `self.mtime_nsec != 0` both seconds *and*
    ///    nanoseconds must agree; otherwise only seconds are compared (some
    ///    filesystems or old git versions store zero for nsec).
    pub fn matches(&self, meta: &std::fs::Metadata) -> bool {
        // Size mismatch is an immediate rejection.
        if meta.len() != u64::from(self.size) {
            return false;
        }

        let Ok(modified) = meta.modified() else {
            return false;
        };

        // Convert SystemTime to (secs, nsecs) since Unix epoch.
        let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) else {
            return false;
        };

        let fs_sec = dur.as_secs() as u32;
        let fs_nsec = dur.subsec_nanos();

        if self.mtime_sec != fs_sec {
            return false;
        }

        // Only compare nanoseconds when the index recorded a non-zero value.
        if self.mtime_nsec != 0 && self.mtime_nsec != fs_nsec {
            return false;
        }

        true
    }
}

/// A single entry in the Git index.
///
/// Carries the workspace-relative path, the 20-byte object ID (SHA-1 or, for
/// SHA-256 repos, the first 20 bytes), and the stat snapshot recorded at
/// staging time.
#[derive(Debug, Clone)]
pub struct IndexEntry {
    /// Workspace-relative path, stored as raw bytes (not necessarily UTF-8).
    pub path: BString,
    /// 20-byte object identifier.
    pub oid: [u8; 20],
    /// Stat fields used for cache invalidation.
    pub stat: IndexStat,
}

/// A parsed Git index file.
///
/// Constructed by `GitIndex::parse`; holds the full list of tracked entries.
/// Extensions other than the root of the cache tree and the trailing 20-byte
/// checksum are intentionally skipped — we only need the entry list for cache
/// validation.
#[derive(Debug, Clone)]
pub struct GitIndex {
    entries: Vec<IndexEntry>,
    symlinks: Vec<BString>,
    cache_tree_root: Option<[u8; 20]>,
    file_mtime: Option<(u32, u32)>,
    file_len: u64,
    checksum: Option<[u8; 20]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexIdentity {
    pub mtime_sec: u32,
    pub mtime_nsec: u32,
    pub len: u64,
    pub checksum: [u8; 20],
}

impl GitIndex {
    /// Parse a raw `.git/index` binary blob.
    ///
    /// Returns `None` if the data is truncated, has an unrecognised magic
    /// value, or carries a version number other than 2, 3, or 4.  Individual
    /// malformed entries also cause `None` to be returned so callers can fall
    /// back to a full `stat(2)` sweep.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let mut cur = Cursor::new(data);

        // ── Header ────────────────────────────────────────────────────────────
        // Magic "DIRC" (stands for "directory cache")
        let magic = cur.take(4)?;
        if magic != b"DIRC" {
            return None;
        }

        let version = cur.u32_be()?;
        if !matches!(version, 2..=4) {
            return None;
        }

        let entry_count = cur.u32_be()? as usize;

        // ── Entry loop ────────────────────────────────────────────────────────
        let mut entries = Vec::with_capacity(entry_count);
        let mut prev_path: Vec<u8> = Vec::new();
        let mut symlinks = Vec::new();

        for _ in 0..entry_count {
            let mut is_symlink = false;
            let entry = if version == 4 {
                parse_entry_v4(&mut cur, &mut prev_path, &mut is_symlink)?
            } else {
                parse_entry_v2v3(&mut cur, version, &mut is_symlink)?
            };
            if is_symlink {
                symlinks.push(entry.path.clone());
            }
            entries.push(entry);
        }

        let cache_tree_root = parse_cache_tree_root(&mut cur);

        Some(GitIndex {
            entries,
            symlinks,
            cache_tree_root,
            file_mtime: None,
            file_len: data.len() as u64,
            checksum: data.last_chunk::<20>().copied(),
        })
    }

    /// Tree OID that the whole index hashes to, when git recorded a valid cache tree.
    ///
    /// Git keeps this root entry current and invalidates it on every index
    /// change below it, so an equal OID means the index holds exactly the
    /// entries of that tree. `None` when the extension is missing or the root
    /// was invalidated.
    pub fn cache_tree_root(&self) -> Option<[u8; 20]> {
        self.cache_tree_root
    }

    /// Total number of tracked entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when the index contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterate over all entries.
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    pub fn symlink_paths(&self) -> &[BString] {
        &self.symlinks
    }

    /// Iterator yielding `(&str, &oid)` pairs.
    ///
    /// Convenience accessor for callers that only need paths and OIDs, e.g.
    /// when building an OID snapshot map. Paths that are not valid UTF-8 are
    /// silently skipped (extremely rare in practice).
    pub fn oid_pairs(&self) -> impl Iterator<Item = (&str, &[u8; 20])> {
        self.entries.iter().filter_map(|e| {
            let path = std::str::from_utf8(e.path.as_slice()).ok()?;
            Some((path, &e.oid))
        })
    }

    /// Construct a `GitIndex` directly from a pre-built list of entries.
    ///
    /// Useful for testing and for callers (e.g. the discovery layer) that
    /// already hold a parsed entry list and want to hand it to `CacheValidator`
    /// without re-serialising to a binary blob.
    pub fn from_entries(entries: Vec<IndexEntry>) -> Self {
        GitIndex {
            entries,
            symlinks: Vec::new(),
            cache_tree_root: None,
            file_mtime: None,
            file_len: 0,
            checksum: None,
        }
    }

    pub fn with_file_mtime(mut self, mtime: std::time::SystemTime) -> Self {
        self.file_mtime = mtime
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| (duration.as_secs() as u32, duration.subsec_nanos()));
        self
    }

    pub fn file_mtime_sec(&self) -> Option<u32> {
        self.file_mtime.map(|(sec, _)| sec)
    }

    pub fn identity(&self) -> Option<IndexIdentity> {
        let (mtime_sec, mtime_nsec) = self.file_mtime?;
        Some(IndexIdentity {
            mtime_sec,
            mtime_nsec,
            len: self.file_len,
            checksum: self.checksum?,
        })
    }

    pub fn is_racy(&self, stat: &IndexStat) -> bool {
        self.file_mtime_sec()
            .is_some_and(|index_mtime_sec| stat.mtime_sec == index_mtime_sec)
    }
}

// ── Internal parsing helpers ──────────────────────────────────────────────────

/// Lightweight cursor over a byte slice.
///
/// All reads advance the internal position; on underflow every method returns
/// `None`, propagating the failure to the caller via `?`.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Cursor { data, pos: 0 }
    }

    /// Current absolute position.
    fn position(&self) -> usize {
        self.pos
    }

    /// Read exactly `n` bytes, advancing the cursor.
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        if end > self.data.len() {
            return None;
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Some(slice)
    }

    /// Read a single byte.
    fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    /// Read a big-endian `u32`.
    fn u32_be(&mut self) -> Option<u32> {
        let bytes = self.take(4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    }

    /// Read a big-endian `u16`.
    fn u16_be(&mut self) -> Option<u16> {
        let bytes = self.take(2)?;
        Some(u16::from_be_bytes(bytes.try_into().ok()?))
    }

    /// Read bytes up to (and including) the next NUL byte.
    ///
    /// Returns the slice *without* the NUL terminator, or `None` if no NUL is
    /// found before the end of data.
    fn take_until_nul(&mut self) -> Option<&'a [u8]> {
        let remaining = self.data.get(self.pos..)?;
        let nul_offset = remaining.iter().position(|&b| b == 0)?;
        let path = &remaining[..nul_offset];
        self.pos += nul_offset + 1; // consume path + NUL
        Some(path)
    }

    /// Decode a Git-style variable-length integer.
    ///
    /// Each byte contributes 7 bits; the MSB signals continuation.  Used by
    /// the v4 prefix-compression scheme.
    fn varint(&mut self) -> Option<usize> {
        let mut value: usize = 0;
        loop {
            let byte = self.u8()?;
            value = (value << 7) | (byte & 0x7F) as usize;
            if byte & 0x80 == 0 {
                break;
            }
        }
        Some(value)
    }
}

fn parse_cache_tree_root(cur: &mut Cursor<'_>) -> Option<[u8; 20]> {
    const CHECKSUM_LEN: usize = 20;
    while cur.data.len().checked_sub(cur.pos)? >= CHECKSUM_LEN + 8 {
        let signature = cur.take(4)?;
        let size = cur.u32_be()? as usize;
        let body = cur.take(size)?;
        if signature != b"TREE" {
            continue;
        }
        let path_end = body.iter().position(|&b| b == 0)?;
        if path_end != 0 {
            return None;
        }
        let rest = &body[1..];
        let space = rest.iter().position(|&b| b == b' ')?;
        let entry_count: i64 = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        if entry_count < 0 {
            return None;
        }
        let rest = &rest[space + 1..];
        let newline = rest.iter().position(|&b| b == b'\n')?;
        let oid_bytes = rest.get(newline + 1..newline + 21)?;
        let mut oid = [0u8; 20];
        oid.copy_from_slice(oid_bytes);
        return Some(oid);
    }
    None
}

/// Parse one v2/v3 index entry starting at the current cursor position.
///
/// The cursor must point to the beginning of an entry (i.e. past the previous
/// entry's padding).
fn parse_entry_v2v3<'a>(
    cur: &mut Cursor<'a>,
    version: u32,
    is_symlink: &mut bool,
) -> Option<IndexEntry> {
    let entry_start = cur.position();

    // ── Stat fields (40 bytes total) ─────────────────────────────────────────
    // Offsets within the 40-byte stat block:
    //   +0  ctime_sec   u32
    //   +4  ctime_nsec  u32
    //   +8  mtime_sec   u32
    //   +12 mtime_nsec  u32
    //   +16 dev         u32
    //   +20 ino         u32
    //   +24 mode        u32
    //   +28 uid         u32
    //   +32 gid         u32
    //   +36 size        u32
    cur.take(8)?; // ctime_sec + ctime_nsec (unused)
    let mtime_sec = cur.u32_be()?;
    let mtime_nsec = cur.u32_be()?;
    cur.take(8)?;
    let mode = cur.u32_be()?;
    *is_symlink = mode & 0o170000 == 0o120000;
    cur.take(8)?;
    let size = cur.u32_be()?;

    // ── OID (20 bytes) ────────────────────────────────────────────────────────
    let oid_bytes = cur.take(20)?;
    let mut oid = [0u8; 20];
    oid.copy_from_slice(oid_bytes);

    // ── Flags (2 bytes) ───────────────────────────────────────────────────────
    let flags = cur.u16_be()?;
    let name_len_raw = (flags & 0x0FFF) as usize;
    let extended = (flags >> 14) & 1 == 1;

    // v3 extended flags (only present when bit 14 of flags is set).
    if version == 3 && extended {
        cur.take(2)?; // skip extended flags
    }

    // ── Path ─────────────────────────────────────────────────────────────────
    let path_bytes: &[u8] = if name_len_raw < 0xFFF {
        // Length is stored directly in the flags field.
        let p = cur.take(name_len_raw)?;
        cur.u8()?; // consume NUL terminator
        p
    } else {
        // Path is ≥ 0xFFF bytes; scan for NUL.
        cur.take_until_nul()?
    };
    let path = BString::from(path_bytes);

    // ── Padding to 8-byte boundary from entry start ──────────────────────────
    // The total fixed portion is 62 bytes (40 stat + 20 oid + 2 flags).
    // For v3 extended entries it is 64 bytes, but the boundary is still
    // calculated from `entry_start`.
    let bytes_consumed = cur.position() - entry_start;
    let remainder = bytes_consumed % 8;
    if remainder != 0 {
        cur.take(8 - remainder)?;
    }

    Some(IndexEntry {
        path,
        oid,
        stat: IndexStat {
            mtime_sec,
            mtime_nsec,
            size,
        },
    })
}

/// Parse one v4 index entry (prefix-compressed paths).
///
/// `prev_path` is updated in-place to reflect the path of the entry just
/// parsed, ready for the next iteration.
fn parse_entry_v4(
    cur: &mut Cursor<'_>,
    prev_path: &mut Vec<u8>,
    is_symlink: &mut bool,
) -> Option<IndexEntry> {
    // ── Stat fields (same layout as v2/v3) ───────────────────────────────────
    cur.take(8)?; // ctime_sec + ctime_nsec (unused)
    let mtime_sec = cur.u32_be()?;
    let mtime_nsec = cur.u32_be()?;
    cur.take(8)?;
    let mode = cur.u32_be()?;
    *is_symlink = mode & 0o170000 == 0o120000;
    cur.take(8)?;
    let size = cur.u32_be()?;

    // ── OID ───────────────────────────────────────────────────────────────────
    let oid_bytes = cur.take(20)?;
    let mut oid = [0u8; 20];
    oid.copy_from_slice(oid_bytes);

    // ── Flags ─────────────────────────────────────────────────────────────────
    let flags = cur.u16_be()?;
    let extended = (flags >> 14) & 1 == 1;
    if extended {
        cur.take(2)?; // skip v3-style extended flags (shouldn't appear in v4, but be safe)
    }

    // ── Prefix-compressed path ────────────────────────────────────────────────
    // `strip_len` bytes are removed from the *end* of `prev_path`.
    let strip_len = cur.varint()?;
    if strip_len > prev_path.len() {
        return None;
    }
    prev_path.truncate(prev_path.len() - strip_len);

    // Append the NUL-terminated suffix.
    let suffix = cur.take_until_nul()?;
    prev_path.extend_from_slice(suffix);

    let path = BString::from(prev_path.as_slice());

    // v4 has no inter-entry padding.
    Some(IndexEntry {
        path,
        oid,
        stat: IndexStat {
            mtime_sec,
            mtime_nsec,
            size,
        },
    })
}
