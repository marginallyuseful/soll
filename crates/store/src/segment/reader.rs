//! Segment file reader with mmap and parsed index.

use crate::segment::format::{
    Key, COMPRESSION_RAW, ENTRY_SIZE, FOOTER_SIZE, FORMAT_VERSION, HEADER_SIZE, MAGIC,
    TRAILER_MAGIC,
};
use memmap2::Mmap;
use rustc_hash::FxHashMap;
use std::cell::Cell;
use std::fs::File;
use std::path::Path;

thread_local! {
    static FORCE_MMAP_FAILURE: Cell<bool> = const { Cell::new(false) };
}

/// Test-only: arm a one-shot mmap-failure injection for the next
/// `Segment::open` call on this thread.
///
/// Why this exists: SEG-015 unifies real mmap errors (e.g. fd exhaustion under
/// load) with the skip-unparseable rule. There is no portable way to make the
/// kernel actually fail `mmap(2)` from a test, so production code routes
/// through this thread-local flag to exercise the warn-and-skip branch.
pub fn inject_mmap_failure_for_next_open() {
    FORCE_MMAP_FAILURE.with(|c| c.set(true));
}

/// A memory-mapped segment file with a parsed hash index.
///
/// Segments are immutable once written. The index is built once at open()
/// and maps keys to (offset, length) pairs within the mmap.
pub struct Segment {
    pub path: std::path::PathBuf,
    mmap: Mmap,
    index: FxHashMap<Key, (u64, u32)>,
}

impl Segment {
    /// Open and parse a segment file.
    ///
    /// Returns `Ok(None)` if the file is malformed, has an unknown FORMAT_VERSION,
    /// an unknown compression byte, a torn footer, or a truncated index.
    /// Logs `tracing::warn!` on every `Ok(None)` case so operators can audit
    /// cache misses without aborting the read path.
    pub fn open(path: &Path) -> std::io::Result<Option<Self>> {
        let file = File::open(path)?;

        // SEG-015 test hook: if the one-shot mmap-failure flag is set, take
        // the same warn-and-skip path a real mmap error would.
        if FORCE_MMAP_FAILURE.with(|c| c.replace(false)) {
            tracing::warn!(
                ?path,
                "test-injected mmap failure; treating segment as cache miss"
            );
            return Ok(None);
        }

        // SAFETY: file is opened read-only and the resulting Mmap is also read-only.
        // External mutations (e.g. another process truncating the file) can change the
        // bytes we observe; this is accepted POSIX/git semantics — the same envelope
        // gix-pack uses for packfile mmaps. Compaction in this crate publishes new
        // segments via temp+rename and only unlinks old segments after the new one
        // is in place, so a Segment held by a reader continues to serve correctly.
        //
        // SEG-015: real mmap errors (e.g. fd exhaustion under sustained load) are
        // logged via tracing::warn and downgraded to `Ok(None)` — same skip-unparseable
        // rule applied to malformed headers and unknown FORMAT_VERSION. This keeps the
        // read path live under resource pressure rather than bubbling EMFILE/ENOMEM up
        // to the caller.
        let mmap = match unsafe { Mmap::map(&file) } {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!(
                    ?path,
                    error = %e,
                    "failed to mmap segment; treating as cache miss"
                );
                return Ok(None);
            }
        };

        if mmap.len() < FOOTER_SIZE {
            tracing::warn!(?path, "segment file shorter than FOOTER_SIZE");
            return Ok(None);
        }

        let header_end = HEADER_SIZE;
        if mmap.len() < header_end {
            tracing::warn!(?path, "segment file shorter than HEADER_SIZE");
            return Ok(None);
        }

        if &mmap[0..4] != MAGIC {
            tracing::warn!(?path, "segment file has bad magic bytes");
            return Ok(None);
        }

        let version = u32::from_le_bytes(mmap[4..8].try_into().expect("slice is exactly 4 bytes"));
        if version != FORMAT_VERSION {
            tracing::warn!(
                ?path,
                ?version,
                expected = FORMAT_VERSION,
                "unknown FORMAT_VERSION"
            );
            return Ok(None);
        }

        let compression = mmap[8];
        if compression != COMPRESSION_RAW {
            tracing::warn!(?path, ?compression, "unknown compression byte");
            return Ok(None);
        }

        let footer_start = mmap.len() - FOOTER_SIZE;
        let footer = &mmap[footer_start..];

        let trailer_magic = &footer[20..24];
        if trailer_magic != TRAILER_MAGIC {
            tracing::warn!(?path, "bad trailer magic");
            return Ok(None);
        }

        let index_off =
            u64::from_le_bytes(footer[0..8].try_into().expect("slice is exactly 8 bytes")) as usize;
        let index_len =
            u64::from_le_bytes(footer[8..16].try_into().expect("slice is exactly 8 bytes"))
                as usize;
        let entry_count =
            u32::from_le_bytes(footer[16..20].try_into().expect("slice is exactly 4 bytes"))
                as usize;

        if index_off
            .checked_add(index_len)
            .is_none_or(|end| end > mmap.len())
        {
            tracing::warn!(
                ?path,
                index_off,
                index_len,
                file_len = mmap.len(),
                "segment index region out of bounds; treating as cache miss"
            );
            return Ok(None);
        }

        let expected_index_len = entry_count * ENTRY_SIZE;
        if index_len != expected_index_len {
            tracing::warn!(?path, ?index_len, ?expected_index_len, "index_len mismatch");
            return Ok(None);
        }

        // SAFETY: bounds-checked above with overflow-safe addition
        let index_region = &mmap[index_off..index_off + index_len];
        let mut index = FxHashMap::with_capacity_and_hasher(entry_count, Default::default());

        for i in 0..entry_count {
            let entry_start = i * ENTRY_SIZE;
            let entry = &index_region[entry_start..entry_start + ENTRY_SIZE];

            let mut key = [0u8; 8];
            key.copy_from_slice(&entry[0..8]);

            let offset =
                u64::from_le_bytes(entry[8..16].try_into().expect("slice is exactly 8 bytes"));
            let len =
                u32::from_le_bytes(entry[16..20].try_into().expect("slice is exactly 4 bytes"));

            index.insert(key, (offset, len));
        }

        Ok(Some(Self {
            path: path.to_path_buf(),
            mmap,
            index,
        }))
    }

    /// Returns the payload for the given key by looking up its offset/length in the in-memory
    /// index and slicing into the mmap. Returns `None` if the key is not present, or if the
    /// stored offset/length would exceed the file bounds — a defensive check for malformed
    /// index entries that survived `open()`.
    pub fn get(&self, key: &Key) -> Option<&[u8]> {
        let (offset, len) = *self.index.get(key)?;
        let offset = offset as usize;
        let len = len as usize;

        if offset
            .checked_add(len)
            .is_none_or(|end| end > self.mmap.len())
        {
            return None;
        }

        // SAFETY: bounds-checked above with overflow-safe addition
        Some(&self.mmap[offset..offset + len])
    }

    /// Iterate over all keys in this segment.
    pub fn keys(&self) -> impl Iterator<Item = &Key> + '_ {
        self.index.keys()
    }

    /// Number of entries in this segment.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Returns true if this segment contains no entries.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
}
