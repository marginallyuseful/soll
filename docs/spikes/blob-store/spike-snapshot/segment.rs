//! Segment-based blob store (LSM-shaped).
//!
//! Each session writes all its new blobs into a single immutable segment file:
//!     <root>/packs/<seq>-<session>.seg
//!
//! Format (little-endian throughout):
//!     magic   "SLLB"      4 bytes
//!     version u32         1
//!     count   u32         number of entries
//!     entries × count:
//!         key   [u8; 8]
//!         offset u64       offset of payload bytes from start of file
//!         len   u32        payload length
//!     payload bytes (concatenated, in entry order)
//!
//! Reads:
//!   1. List `packs/` at open, mmap each segment, parse fixed-size header.
//!   2. Build merged in-memory index `HashMap<Key, (segment_id, offset, len)>`.
//!      Last write wins (newer segments override older).
//!   3. `get(key)` is a hash lookup + slice into the segment's mmap.
//!
//! Writes (during a session):
//!   - Buffer `(key, bytes)` in memory.
//!   - On `flush`, write one new segment to a temp name, rename atomically.
//!
//! Multi-process:
//!   - Two processes writing different segments: trivially safe (different names).
//!   - Reader missing a key: rescan `packs/` (cheap) and retry.
//!   - Compactor: merge N segments into 1 under an advisory `flock` on
//!     `packs/.compact.lock`, then unlink absorbed segments.
//!
//! No fsync — same posture as git's `core.fsync` default.

use memmap2::Mmap;
use rustc_hash::FxHashMap;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAGIC: &[u8; 4] = b"SLLB";
const VERSION: u32 = 1;
const HEADER_SIZE: usize = 4 + 4 + 4; // magic + version + count
const ENTRY_SIZE: usize = 8 + 8 + 4;  // key + offset + len

pub type Key = [u8; 8];

/// One mmap'd segment file, plus its parsed index.
struct Segment {
    #[allow(dead_code)]
    path: PathBuf,
    mmap: Mmap,
    /// Hash index built once at load. Maps key → (offset, len) within `mmap`.
    index: FxHashMap<Key, (u64, u32)>,
}

impl Segment {
    fn open(path: &Path) -> io::Result<Option<Self>> {
        let f = fs::File::open(path)?;
        let mmap = unsafe { Mmap::map(&f)? };
        if mmap.len() < HEADER_SIZE { return Ok(None); }
        if &mmap[0..4] != MAGIC { return Ok(None); }
        let version = u32::from_le_bytes(mmap[4..8].try_into().unwrap());
        if version != VERSION { return Ok(None); }
        let count = u32::from_le_bytes(mmap[8..12].try_into().unwrap()) as usize;
        let entries_start = HEADER_SIZE;
        let entries_end = entries_start + count * ENTRY_SIZE;
        if mmap.len() < entries_end { return Ok(None); }

        let mut index = FxHashMap::with_capacity_and_hasher(count, Default::default());
        for i in 0..count {
            let off = entries_start + i * ENTRY_SIZE;
            let mut k = [0u8; 8]; k.copy_from_slice(&mmap[off..off+8]);
            let payload_off = u64::from_le_bytes(mmap[off+8..off+16].try_into().unwrap());
            let payload_len = u32::from_le_bytes(mmap[off+16..off+20].try_into().unwrap());
            index.insert(k, (payload_off, payload_len));
        }
        Ok(Some(Self { path: path.to_path_buf(), mmap, index }))
    }

    fn get(&self, k: &Key) -> Option<&[u8]> {
        let (off, len) = *self.index.get(k)?;
        let off = off as usize; let len = len as usize;
        if off + len > self.mmap.len() { return None; }
        Some(&self.mmap[off..off+len])
    }
}

pub struct SegmentStore {
    root: PathBuf,
    /// Segments loaded at open (newest last for last-write-wins semantics on iter).
    segments: Mutex<Vec<Segment>>,
    /// In-memory write buffer, drained on `flush`.
    pending: Mutex<Vec<(Key, Vec<u8>)>>,
    /// Process-unique session id used in segment filenames.
    session_id: u64,
}

impl SegmentStore {
    pub fn open(root: &Path) -> io::Result<Self> {
        let packs = root.join("packs");
        fs::create_dir_all(&packs)?;
        let mut segs = Vec::new();
        for entry in fs::read_dir(&packs)? {
            let entry = entry?;
            let p = entry.path();
            if p.extension().map(|e| e == "seg").unwrap_or(false) {
                if let Some(s) = Segment::open(&p)? { segs.push(s); }
            }
        }
        // Sort by filename so iteration order is deterministic; newer
        // (larger seq) wins on conflict because we insert later.
        segs.sort_by_key(|s| s.path.clone());
        let session_id = {
            let pid = std::process::id() as u64;
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
            (nanos << 16) ^ pid
        };
        Ok(Self {
            root: root.to_path_buf(),
            segments: Mutex::new(segs),
            pending: Mutex::new(Vec::new()),
            session_id,
        })
    }

    pub fn put(&self, key: Key, payload: Vec<u8>) {
        self.pending.lock().unwrap().push((key, payload));
    }

    pub fn get(&self, key: &Key) -> Option<Vec<u8>> {
        // Pending first (most recent writes from this process).
        {
            let pending = self.pending.lock().unwrap();
            // Iterate in reverse for last-write-wins.
            for (k, v) in pending.iter().rev() {
                if k == key { return Some(v.clone()); }
            }
        }
        // Then segments, newest first.
        let segs = self.segments.lock().unwrap();
        for seg in segs.iter().rev() {
            if let Some(bytes) = seg.get(key) {
                return Some(bytes.to_vec());
            }
        }
        None
    }

    /// Iterate every key currently visible (across all segments).
    /// Last-write-wins: a key in multiple segments is yielded once.
    pub fn iter_all_keys(&self) -> Vec<Key> {
        let segs = self.segments.lock().unwrap();
        let mut seen: std::collections::HashSet<Key> = std::collections::HashSet::new();
        for seg in segs.iter() {
            for k in seg.index.keys() { seen.insert(*k); }
        }
        seen.into_iter().collect()
    }

    /// Re-scan packs/ for new segments written by other processes.
    /// Equivalent to git's `reprepare_packed_git()`.
    pub fn reprepare(&self) -> io::Result<()> {
        let packs = self.root.join("packs");
        let mut segs = self.segments.lock().unwrap();
        let known: std::collections::HashSet<PathBuf> = segs.iter().map(|s| s.path.clone()).collect();
        for entry in fs::read_dir(&packs)? {
            let entry = entry?;
            let p = entry.path();
            if p.extension().map(|e| e == "seg").unwrap_or(false) && !known.contains(&p) {
                if let Some(s) = Segment::open(&p)? { segs.push(s); }
            }
        }
        segs.sort_by_key(|s| s.path.clone());
        Ok(())
    }

    /// Get with reprepare-on-miss (the staleness-retry pattern).
    pub fn get_with_retry(&self, key: &Key) -> io::Result<Option<Vec<u8>>> {
        if let Some(v) = self.get(key) { return Ok(Some(v)); }
        self.reprepare()?;
        Ok(self.get(key))
    }

    /// Flush the in-memory buffer into a new segment file.
    pub fn flush(&self) -> io::Result<()> {
        let entries: Vec<(Key, Vec<u8>)> = std::mem::take(&mut *self.pending.lock().unwrap());
        if entries.is_empty() { return Ok(()); }

        let packs = self.root.join("packs");
        let seq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let final_path = packs.join(format!("{seq:032x}-{:016x}.seg", self.session_id));
        let tmp_path = packs.join(format!("{seq:032x}-{:016x}.seg.tmp", self.session_id));

        {
            let f = fs::File::create(&tmp_path)?;
            let mut w = BufWriter::with_capacity(1 << 16, f);

            w.write_all(MAGIC)?;
            w.write_all(&VERSION.to_le_bytes())?;
            w.write_all(&(entries.len() as u32).to_le_bytes())?;

            // Compute offsets up front so we can write the index in one pass.
            let mut payload_off = (HEADER_SIZE + entries.len() * ENTRY_SIZE) as u64;
            for (k, payload) in &entries {
                w.write_all(k)?;
                w.write_all(&payload_off.to_le_bytes())?;
                w.write_all(&(payload.len() as u32).to_le_bytes())?;
                payload_off += payload.len() as u64;
            }
            for (_, payload) in &entries { w.write_all(payload)?; }
            w.flush()?;
        }
        fs::rename(&tmp_path, &final_path)?;

        // Make the new segment visible to subsequent reads in this process.
        if let Some(seg) = Segment::open(&final_path)? {
            self.segments.lock().unwrap().push(seg);
        }
        Ok(())
    }
}


/// Compact every `.seg` file under `<root>/packs/` into a single new segment,
/// excluding any key in `drop_keys`. Atomic: writes the new segment to a temp
/// name, renames in, then unlinks the old segments.
///
/// Locking is the caller's responsibility — in production this should run
/// under an advisory `flock` on `<root>/packs/.compact.lock` so two compactors
/// don't race.
pub fn compact(root: &Path, drop_keys: &std::collections::HashSet<Key>) -> io::Result<PathBuf> {
    let packs = root.join("packs");
    fs::create_dir_all(&packs)?;

    // Discover existing segments, sorted oldest-first so newer overrides older.
    let mut old: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&packs)? {
        let entry = entry?;
        let p = entry.path();
        if p.extension().map(|e| e == "seg").unwrap_or(false) { old.push(p); }
    }
    old.sort();

    // Build merged in-memory map (last write wins).
    let mut merged: FxHashMap<Key, Vec<u8>> = FxHashMap::default();
    for p in &old {
        if let Some(seg) = Segment::open(p)? {
            for (k, &(off, len)) in &seg.index {
                if drop_keys.contains(k) { continue; }
                let bytes = &seg.mmap[off as usize .. off as usize + len as usize];
                merged.insert(*k, bytes.to_vec());
            }
        }
    }

    // Write merged segment.
    let seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let final_path = packs.join(format!("{seq:032x}-compact.seg"));
    let tmp_path = packs.join(format!("{seq:032x}-compact.seg.tmp"));
    {
        let f = fs::File::create(&tmp_path)?;
        let mut w = BufWriter::with_capacity(1 << 16, f);
        w.write_all(MAGIC)?;
        w.write_all(&VERSION.to_le_bytes())?;
        w.write_all(&(merged.len() as u32).to_le_bytes())?;
        let mut payload_off = (HEADER_SIZE + merged.len() * ENTRY_SIZE) as u64;
        let entries: Vec<(Key, Vec<u8>)> = merged.into_iter().collect();
        for (k, payload) in &entries {
            w.write_all(k)?;
            w.write_all(&payload_off.to_le_bytes())?;
            w.write_all(&(payload.len() as u32).to_le_bytes())?;
            payload_off += payload.len() as u64;
        }
        for (_, payload) in &entries { w.write_all(payload)?; }
        w.flush()?;
    }
    fs::rename(&tmp_path, &final_path)?;
    // Unlink absorbed segments AFTER the new one is in place.
    for p in &old { let _ = fs::remove_file(p); }
    Ok(final_path)
}


// -------- helpers extracted for compactor --------

/// Return all `.seg` paths in `packs_dir`, sorted oldest-first.
pub fn list_segments(packs_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(packs_dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.extension().map(|e| e == "seg").unwrap_or(false) {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}

/// Merge `inputs` into one new segment, dropping any key in `drop_keys`.
/// Atomic: writes to `*.tmp`, renames in, unlinks inputs after.
pub fn compact_segments_to(
    packs_dir: &Path,
    inputs: &[PathBuf],
    drop_keys: &std::collections::HashSet<Key>,
) -> io::Result<PathBuf> {
    // Build merged map (oldest first; later overrides).
    let mut merged: FxHashMap<Key, Vec<u8>> = FxHashMap::default();
    for p in inputs {
        if let Some(seg) = Segment::open(p)? {
            for (k, &(off, len)) in &seg.index {
                if drop_keys.contains(k) { continue; }
                let bytes = &seg.mmap[off as usize .. off as usize + len as usize];
                merged.insert(*k, bytes.to_vec());
            }
        }
    }

    let seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let final_path = packs_dir.join(format!("{seq:032x}-compact.seg"));
    let tmp_path = packs_dir.join(format!("{seq:032x}-compact.seg.tmp"));
    {
        let f = fs::File::create(&tmp_path)?;
        let mut w = BufWriter::with_capacity(1 << 16, f);
        w.write_all(MAGIC)?;
        w.write_all(&VERSION.to_le_bytes())?;
        w.write_all(&(merged.len() as u32).to_le_bytes())?;
        let mut payload_off = (HEADER_SIZE + merged.len() * ENTRY_SIZE) as u64;
        let entries: Vec<(Key, Vec<u8>)> = merged.into_iter().collect();
        for (k, payload) in &entries {
            w.write_all(k)?;
            w.write_all(&payload_off.to_le_bytes())?;
            w.write_all(&(payload.len() as u32).to_le_bytes())?;
            payload_off += payload.len() as u64;
        }
        for (_, payload) in &entries { w.write_all(payload)?; }
        w.flush()?;
    }
    fs::rename(&tmp_path, &final_path)?;
    for p in inputs { let _ = fs::remove_file(p); }
    Ok(final_path)
}
