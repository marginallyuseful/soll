//! Segment file writer.
//!
//! Provides atomic write of segment files via temp + rename.

use crate::segment::format::{
    Key, COMPRESSION_RAW, ENTRY_SIZE, FORMAT_VERSION, HEADER_SIZE, MAGIC, TRAILER_MAGIC,
};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Write `entries` (key + raw postcard payload) to a new segment file at `final_path`.
///
/// Implementation:
///   1. Build at <final_path>.tmp: [header][payloads concatenated][index entries][footer].
///   2. BufWriter::flush() — no fsync (per brief: matches git core.fsync default).
///   3. fs::rename(<final_path>.tmp, <final_path>) — atomic publish.
///
/// No-op (returns Ok(())) when `entries` is empty so callers can call unconditionally.
pub fn write_segment(final_path: &Path, entries: &[(Key, Vec<u8>)]) -> std::io::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    let tmp_path = final_path.with_extension("seg.tmp");

    let file = fs::File::create(&tmp_path)?;
    let mut writer = BufWriter::with_capacity(1 << 16, file);

    // Write header: [magic:4][version:u32][compression:u8][reserved:[u8;3]]
    writer.write_all(MAGIC)?;
    writer.write_all(&FORMAT_VERSION.to_le_bytes())?;
    writer.write_all(&[COMPRESSION_RAW])?;
    writer.write_all(&[0u8; 3])?; // reserved

    // Write payloads and compute offsets
    let mut offsets = Vec::with_capacity(entries.len());
    let mut current_offset = HEADER_SIZE as u64;

    for (_, payload) in entries {
        offsets.push((current_offset, payload.len() as u32));
        writer.write_all(payload)?;
        current_offset += payload.len() as u64;
    }

    // Write index entries: [key:[u8;8]][offset:u64][len:u32]
    let index_off = current_offset;
    for (i, (key, _)) in entries.iter().enumerate() {
        writer.write_all(key)?;
        let (offset, len) = offsets[i];
        writer.write_all(&offset.to_le_bytes())?;
        writer.write_all(&len.to_le_bytes())?;
    }

    // Write footer: [index_off:u64][index_len:u64][entry_count:u32][trailer_magic:4]
    let index_len = (entries.len() * ENTRY_SIZE) as u64;
    writer.write_all(&index_off.to_le_bytes())?;
    writer.write_all(&index_len.to_le_bytes())?;
    writer.write_all(&(entries.len() as u32).to_le_bytes())?;
    writer.write_all(TRAILER_MAGIC)?;

    // Flush but don't fsync (per brief: matches git core.fsync default)
    writer.flush()?;

    // Atomic publish via rename
    fs::rename(&tmp_path, final_path)?;

    Ok(())
}

/// Generate a unique segment filename in `packs_dir`: `{seq:032x}-{session_id:016x}.seg`,
/// where `seq` is nanos-since-epoch (monotonic enough at process granularity) and
/// `session_id` is supplied by the caller. The 032x width preserves filename sort
/// order for nanos timestamps until ~year 2554 (2^128 ns).
pub fn segment_filename(packs_dir: &Path, session_id: u64) -> std::path::PathBuf {
    let seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();

    packs_dir.join(format!("{seq:032x}-{session_id:016x}.seg"))
}
