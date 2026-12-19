/// Pack file reader with index lookup and delta resolution.
///
/// When git runs `git gc` or `git repack`, loose objects are compressed into
/// pack files (`.pack`) with companion index files (`.idx`). This module
/// reads pack index v2 to locate objects by OID, then reads pack objects
/// including full delta chain resolution (OFS_DELTA and REF_DELTA).
///
/// # Pack index v2 format
///
/// ```text
/// 4 bytes: magic "\xff\x74\x4f\x63"
/// 4 bytes: version (2)
/// 256 * 4 bytes: fanout table (cumulative count per first-byte bucket)
/// N * 20 bytes: sorted OID table
/// N * 4 bytes: CRC32 table (unused by us)
/// N * 4 bytes: 32-bit offset table (high bit set → large offset table entry)
/// (optional large offset table, 8 bytes each)
/// 20 bytes: pack checksum
/// 20 bytes: index checksum
/// ```
///
/// # Pack object header
///
/// Each object starts with a variable-length type+size encoding:
/// - First byte: bits 6-4 = type (1-4 base, 6=OFS_DELTA, 7=REF_DELTA),
///   bits 3-0 = size bits 0-3. Bit 7 = continuation.
/// - Subsequent bytes: 7 bits of size each, shifted left by 4, 11, 18, ...
///
/// # Delta format
///
/// ```text
/// source_size: varint
/// target_size: varint
/// instructions: repeated copy or insert
/// ```
///
/// Copy instruction (bit 7 set):
/// - Bits 0-3: which of 4 offset bytes follow (little-endian)
/// - Bits 4-6: which of 3 size bytes follow (little-endian)
/// - If resulting size is 0, it means 0x10000
///
/// Insert instruction (bit 7 clear):
/// - Lower 7 bits = length N, followed by N literal bytes.
/// - N must be > 0 (a zero byte is reserved/invalid).
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::ZlibDecoder;
use memmap2::Mmap;

use crate::types::{GitObject, ObjectKind};

/// Maximum delta chain depth to prevent runaway recursion on corrupt packs.
const MAX_DELTA_DEPTH: usize = 64;

/// A loaded pack index providing OID-to-offset lookup.
///
/// Holds the raw bytes of the `.idx` file and the path to the corresponding
/// `.pack` file. The fanout table and OID table are read directly from the
/// memory-mapped index data.
pub(crate) struct PackIndex {
    /// Raw bytes of the entire `.idx` file.
    data: Vec<u8>,
    /// Path to the companion `.pack` file.
    pack_path: PathBuf,
    /// Total number of objects in this pack (from fanout[255]).
    object_count: u32,
}

impl PackIndex {
    /// Load a pack index from an `.idx` file path.
    ///
    /// Validates the magic number and version, then extracts the object count
    /// from the fanout table.
    fn load(idx_path: &Path) -> Option<Self> {
        let data = fs::read(idx_path).ok()?;

        // Validate magic + version.
        if data.len() < 8 {
            return None;
        }
        if &data[0..4] != b"\xfftOc" {
            return None;
        }
        let version = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        if version != 2 {
            return None;
        }

        // Object count from fanout[255].
        let fanout_offset = 8 + 255 * 4;
        if data.len() < fanout_offset + 4 {
            return None;
        }
        let object_count = read_u32_be(&data, fanout_offset);

        // Derive pack path from idx path.
        let pack_path = idx_path.with_extension("pack");

        Some(PackIndex {
            data,
            pack_path,
            object_count,
        })
    }

    fn oids_with_prefix(&self, hex_prefix: &str) -> Vec<[u8; 20]> {
        let first_byte = u8::from_str_radix(&hex_prefix[..2], 16).unwrap_or(0) as usize;
        let lo = if first_byte == 0 {
            0
        } else {
            read_u32_be(&self.data, 8 + (first_byte - 1) * 4) as usize
        };
        let hi = read_u32_be(&self.data, 8 + first_byte * 4) as usize;
        let oid_table_start = 8 + 256 * 4;
        (lo..hi)
            .filter_map(|i| {
                let start = oid_table_start + i * 20;
                let oid: [u8; 20] = self.data.get(start..start + 20)?.try_into().ok()?;
                crate::util::bytes_to_hex(&oid)
                    .starts_with(hex_prefix)
                    .then_some(oid)
            })
            .collect()
    }

    /// Look up an OID in the index and return its offset in the pack file.
    ///
    /// Uses the fanout table to narrow the binary search range, then does
    /// a binary search over the OID table.
    fn find_offset(&self, oid: &[u8; 20]) -> Option<u64> {
        let first_byte = oid[0] as usize;

        // Get the search range from the fanout table.
        let lo = if first_byte == 0 {
            0u32
        } else {
            read_u32_be(&self.data, 8 + (first_byte - 1) * 4)
        };
        let hi = read_u32_be(&self.data, 8 + first_byte * 4);

        if lo >= hi {
            return None;
        }

        // Binary search in the OID table.
        let oid_table_start = 8 + 256 * 4; // after header + fanout
        let n = self.object_count as usize;

        let mut left = lo as usize;
        let mut right = hi as usize;

        while left < right {
            let mid = left + (right - left) / 2;
            let entry_start = oid_table_start + mid * 20;
            let entry_oid = &self.data[entry_start..entry_start + 20];

            match entry_oid.cmp(oid.as_slice()) {
                std::cmp::Ordering::Less => left = mid + 1,
                std::cmp::Ordering::Greater => right = mid,
                std::cmp::Ordering::Equal => {
                    // Found it. Read offset from the offset table.
                    // Offset table starts after: header(8) + fanout(1024) + oids(n*20) + crcs(n*4)
                    let offset_table_start = oid_table_start + n * 20 + n * 4;
                    let raw_offset = read_u32_be(&self.data, offset_table_start + mid * 4);

                    if raw_offset & 0x8000_0000 != 0 {
                        // Large offset: index into the 64-bit offset table.
                        let large_idx = (raw_offset & 0x7FFF_FFFF) as usize;
                        let large_table_start = offset_table_start + n * 4;
                        let large_offset =
                            read_u64_be(&self.data, large_table_start + large_idx * 8);
                        return Some(large_offset);
                    }
                    return Some(raw_offset as u64);
                }
            }
        }

        None
    }
}

/// Read a big-endian u32 from a byte slice at the given offset.
fn read_u32_be(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

/// Read a big-endian u64 from a byte slice at the given offset.
fn read_u64_be(data: &[u8], offset: usize) -> u64 {
    u64::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
        data[offset + 4],
        data[offset + 5],
        data[offset + 6],
        data[offset + 7],
    ])
}

/// Read a pack object at the given offset, resolving deltas recursively.
///
/// `pack_data` is the raw contents of the `.pack` file. `pack_index` is
/// needed for REF_DELTA resolution (to find a base object by OID).
/// Returns `None` on corrupt data or if the delta chain exceeds `MAX_DELTA_DEPTH`.
fn read_pack_object(
    pack_data: &[u8],
    offset: u64,
    pack_index: &PackIndex,
    depth: usize,
) -> Option<GitObject> {
    if depth > MAX_DELTA_DEPTH {
        return None;
    }

    let mut pos = offset as usize;
    if pos >= pack_data.len() {
        return None;
    }

    // Read the type+size varint header.
    let first = pack_data[pos];
    pos += 1;

    let obj_type = (first >> 4) & 0x07;
    let mut size = (first & 0x0f) as u64;
    let mut shift = 4u32;

    let mut byte = first;
    while byte & 0x80 != 0 {
        if pos >= pack_data.len() {
            return None;
        }
        byte = pack_data[pos];
        pos += 1;
        size |= ((byte & 0x7f) as u64) << shift;
        shift += 7;
    }

    match obj_type {
        // Base object types: commit(1), tree(2), blob(3), tag(4)
        1..=4 => {
            let kind = match obj_type {
                1 => ObjectKind::Commit,
                2 => ObjectKind::Tree,
                3 => ObjectKind::Blob,
                4 => ObjectKind::Tag,
                _ => unreachable!(),
            };
            let data = zlib_decompress(&pack_data[pos..], size as usize)?;
            Some(GitObject { kind, data })
        }

        // OFS_DELTA (type 6): negative offset to base object in same pack.
        6 => {
            let (neg_offset, bytes_read) = read_ofs_delta_offset(&pack_data[pos..])?;
            pos += bytes_read;

            let base_offset = offset.checked_sub(neg_offset)?;
            let base = read_pack_object(pack_data, base_offset, pack_index, depth + 1)?;

            let delta_data = zlib_decompress(&pack_data[pos..], size as usize)?;
            let result_data = apply_delta(&base.data, &delta_data)?;

            Some(GitObject {
                kind: base.kind,
                data: result_data,
            })
        }

        // REF_DELTA (type 7): 20-byte base OID.
        7 => {
            if pos + 20 > pack_data.len() {
                return None;
            }
            let mut base_oid = [0u8; 20];
            base_oid.copy_from_slice(&pack_data[pos..pos + 20]);
            pos += 20;

            let base_pack_offset = pack_index.find_offset(&base_oid)?;
            let base = read_pack_object(pack_data, base_pack_offset, pack_index, depth + 1)?;

            let delta_data = zlib_decompress(&pack_data[pos..], size as usize)?;
            let result_data = apply_delta(&base.data, &delta_data)?;

            Some(GitObject {
                kind: base.kind,
                data: result_data,
            })
        }

        _ => None,
    }
}

/// Read the OFS_DELTA negative offset encoding.
///
/// The encoding is a variable-length big-endian integer where each byte
/// contributes 7 bits. The first byte's value is the initial value.
/// Each subsequent byte adds 1 to the accumulated value (to avoid ambiguity
/// since a leading zero byte would be valid), shifts left 7, then ORs in
/// the new 7 bits.
///
/// Returns (offset, bytes_consumed).
fn read_ofs_delta_offset(data: &[u8]) -> Option<(u64, usize)> {
    if data.is_empty() {
        return None;
    }

    let mut pos = 0;
    let mut byte = data[pos];
    pos += 1;
    let mut value = (byte & 0x7f) as u64;

    while byte & 0x80 != 0 {
        if pos >= data.len() {
            return None;
        }
        byte = data[pos];
        pos += 1;
        // Add 1 to avoid encoding ambiguity, then shift and OR.
        value = ((value + 1) << 7) | (byte & 0x7f) as u64;
    }

    Some((value, pos))
}

/// Apply a git delta to a base object to produce the target object.
///
/// Delta format:
/// 1. Source size (varint) — must match `base.len()`
/// 2. Target size (varint) — the output will be this size
/// 3. Instruction stream: copy (bit 7 set) or insert (bit 7 clear)
fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0;

    // Read source size varint.
    let (_source_size, consumed) = read_size_varint(&delta[pos..])?;
    pos += consumed;

    // Read target size varint.
    let (target_size, consumed) = read_size_varint(&delta[pos..])?;
    pos += consumed;

    let mut result = Vec::with_capacity(target_size as usize);

    while pos < delta.len() {
        let cmd = delta[pos];
        pos += 1;

        if cmd & 0x80 != 0 {
            // Copy instruction.
            let (copy_offset, copy_size, bytes_read) = decode_copy_instruction(cmd, &delta[pos..])?;
            pos += bytes_read;

            let src_start = copy_offset as usize;
            let src_end = src_start + copy_size as usize;
            if src_end > base.len() {
                return None;
            }
            result.extend_from_slice(&base[src_start..src_end]);
        } else if cmd != 0 {
            // Insert instruction: cmd is the number of literal bytes.
            let len = cmd as usize;
            if pos + len > delta.len() {
                return None;
            }
            result.extend_from_slice(&delta[pos..pos + len]);
            pos += len;
        } else {
            // cmd == 0 with bit 7 clear is reserved/invalid.
            return None;
        }
    }

    if result.len() != target_size as usize {
        return None;
    }

    Some(result)
}

/// Decode a copy instruction's offset and size from the delta stream.
///
/// The `cmd` byte has bit 7 set. Bits 0-3 indicate which of 4 offset bytes
/// are present (little-endian order). Bits 4-6 indicate which of 3 size
/// bytes are present. If the resulting size is 0, it means 0x10000.
///
/// Returns (offset, size, bytes_consumed).
fn decode_copy_instruction(cmd: u8, data: &[u8]) -> Option<(u32, u32, usize)> {
    let mut pos = 0;
    let mut offset: u32 = 0;
    let mut size: u32 = 0;

    // Read offset bytes (bits 0-3 of cmd).
    if cmd & 0x01 != 0 {
        if pos >= data.len() {
            return None;
        }
        offset |= data[pos] as u32;
        pos += 1;
    }
    if cmd & 0x02 != 0 {
        if pos >= data.len() {
            return None;
        }
        offset |= (data[pos] as u32) << 8;
        pos += 1;
    }
    if cmd & 0x04 != 0 {
        if pos >= data.len() {
            return None;
        }
        offset |= (data[pos] as u32) << 16;
        pos += 1;
    }
    if cmd & 0x08 != 0 {
        if pos >= data.len() {
            return None;
        }
        offset |= (data[pos] as u32) << 24;
        pos += 1;
    }

    // Read size bytes (bits 4-6 of cmd).
    if cmd & 0x10 != 0 {
        if pos >= data.len() {
            return None;
        }
        size |= data[pos] as u32;
        pos += 1;
    }
    if cmd & 0x20 != 0 {
        if pos >= data.len() {
            return None;
        }
        size |= (data[pos] as u32) << 8;
        pos += 1;
    }
    if cmd & 0x40 != 0 {
        if pos >= data.len() {
            return None;
        }
        size |= (data[pos] as u32) << 16;
        pos += 1;
    }

    // A copy_size of 0 means 0x10000.
    if size == 0 {
        size = 0x10000;
    }

    Some((offset, size, pos))
}

/// Read a delta-format size varint.
///
/// Each byte contributes 7 bits of size, starting from the least significant.
/// Bit 7 is the continuation flag.
///
/// Returns (value, bytes_consumed).
fn read_size_varint(data: &[u8]) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    let mut pos = 0;

    loop {
        if pos >= data.len() {
            return None;
        }
        let byte = data[pos];
        pos += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }

    Some((value, pos))
}

/// Decompress zlib data, expecting the given uncompressed size.
///
/// Uses a `ZlibDecoder` to inflate the compressed data. The `expected_size`
/// is used only for pre-allocating the output buffer.
fn zlib_decompress(compressed: &[u8], expected_size: usize) -> Option<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(compressed);
    let mut result = Vec::with_capacity(expected_size);
    decoder.read_to_end(&mut result).ok()?;
    Some(result)
}

/// A loaded pack file with its index, ready for repeated lookups.
///
/// Holds a parsed [`PackIndex`] (for OID-to-offset binary search) and a
/// memory-mapped view of the `.pack` data. This avoids re-reading the
/// (potentially hundreds-of-MB) pack and index files on every object lookup.
///
/// Created by [`load_all_packs`] at `GitOdb::open()` time and reused for
/// all subsequent `read_object()` calls.
pub(crate) struct CachedPack {
    /// The parsed pack index, providing OID-to-offset lookup.
    index: PackIndex,
    /// Memory-mapped contents of the `.pack` file. Derefs to `&[u8]`, so
    /// it plugs directly into `read_pack_object()`.
    data: Mmap,
}

/// Load all pack indices in `objects_dir/pack/` and mmap their companion
/// `.pack` files.
///
/// Called once during `GitOdb::open()` to cache pack data for the lifetime
/// of the ODB handle. Each `.idx` file is parsed into a [`PackIndex`] and
/// its `.pack` file is memory-mapped into a [`CachedPack`].
///
/// Returns an empty vec if no packs exist or the directory is unreadable.
pub(crate) fn load_all_packs(objects_dir: &Path) -> Vec<CachedPack> {
    let pack_dir = objects_dir.join("pack");
    let entries = match fs::read_dir(&pack_dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };

    let mut packs = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("idx") {
            continue;
        }

        let index = match PackIndex::load(&path) {
            Some(i) => i,
            None => continue,
        };

        let file = match fs::File::open(&index.pack_path) {
            Ok(f) => f,
            Err(_) => continue,
        };

        // SAFETY: The file is opened read-only and the mmap is used only for
        // the lifetime of the CachedPack. If another process truncates the
        // pack file while we hold the mmap, reads from the mapping will
        // return zeros or SIGBUS — but this is the same safety profile as
        // git's own mmap-based pack reader.
        let mmap = match unsafe { Mmap::map(&file) } {
            Ok(m) => m,
            Err(_) => continue,
        };

        packs.push(CachedPack { index, data: mmap });
    }

    packs
}

pub(crate) fn pack_oids_with_prefix(packs: &[CachedPack], hex_prefix: &str) -> Vec<[u8; 20]> {
    packs
        .iter()
        .flat_map(|pack| pack.index.oids_with_prefix(hex_prefix))
        .collect()
}

/// Search pre-loaded packs for an object by OID.
///
/// Iterates the cached pack indices to find the OID, then reads the object
/// from the corresponding memory-mapped pack data. This is O(packs * log N)
/// per lookup with zero disk I/O, compared to the uncached path which
/// re-reads the full `.idx` and `.pack` files each time.
pub(crate) fn read_object_from_packs(packs: &[CachedPack], oid: &[u8; 20]) -> Option<GitObject> {
    for pack in packs {
        if let Some(offset) = pack.index.find_offset(oid) {
            return read_pack_object(&pack.data, offset, &pack.index, 0);
        }
    }
    None
}

/// Return the decompressed size of a pack object without reconstructing its data.
///
/// For base objects (commit, tree, blob, tag) the size is encoded directly in
/// the varint header — **no zlib decompression at all**.
///
/// For delta objects (OFS_DELTA, REF_DELTA) the delta instruction stream must
/// be decompressed to read the target-size varint, but the base object is
/// **not** reconstructed and the delta is not applied. This is significantly
/// cheaper than a full [`read_pack_object`] call when only the size is needed.
fn read_pack_object_size(
    pack_data: &[u8],
    offset: u64,
    _pack_index: &PackIndex,
    depth: usize,
) -> Option<u64> {
    if depth > MAX_DELTA_DEPTH {
        return None;
    }

    let mut pos = offset as usize;
    if pos >= pack_data.len() {
        return None;
    }

    // Read the type+size varint header (identical to read_pack_object).
    let first = pack_data[pos];
    pos += 1;

    let obj_type = (first >> 4) & 0x07;
    let mut size = (first & 0x0f) as u64;
    let mut shift = 4u32;

    let mut byte = first;
    while byte & 0x80 != 0 {
        if pos >= pack_data.len() {
            return None;
        }
        byte = pack_data[pos];
        pos += 1;
        size |= ((byte & 0x7f) as u64) << shift;
        shift += 7;
    }

    match obj_type {
        // Base object types: the header size IS the decompressed data size.
        1..=4 => Some(size),

        // OFS_DELTA: skip the negative-offset varint, decompress the delta
        // instruction stream, and read the target_size varint from it.
        6 => {
            let (_, bytes_read) = read_ofs_delta_offset(&pack_data[pos..])?;
            pos += bytes_read;
            let delta_data = zlib_decompress(&pack_data[pos..], size as usize)?;
            read_delta_target_size(&delta_data)
        }

        // REF_DELTA: skip the 20-byte base OID, decompress and read target_size.
        7 => {
            if pos + 20 > pack_data.len() {
                return None;
            }
            pos += 20;
            let delta_data = zlib_decompress(&pack_data[pos..], size as usize)?;
            read_delta_target_size(&delta_data)
        }

        _ => None,
    }
}

/// Extract the target (output) size from the beginning of a decompressed delta.
///
/// Delta format starts with two varints: `source_size` then `target_size`.
/// We skip `source_size` and return `target_size`.
fn read_delta_target_size(delta: &[u8]) -> Option<u64> {
    let (_source_size, consumed) = read_size_varint(delta)?;
    let (target_size, _) = read_size_varint(&delta[consumed..])?;
    Some(target_size)
}

/// Search pre-loaded packs for an object's decompressed size by OID.
///
/// Like [`read_object_from_packs`] but returns only the size, avoiding full
/// data reconstruction for base objects and delta application for delta objects.
pub(crate) fn read_object_size_from_packs(packs: &[CachedPack], oid: &[u8; 20]) -> Option<u64> {
    for pack in packs {
        if let Some(offset) = pack.index.find_offset(oid) {
            return read_pack_object_size(&pack.data, offset, &pack.index, 0);
        }
    }
    None
}

/// Read a pack object by OID, searching all pack indices in the objects directory.
///
/// Scans `.git/objects/pack/*.idx` for the given OID and reads the object
/// from the corresponding `.pack` file, resolving any delta chains.
///
/// **Note:** This function re-reads the `.idx` and `.pack` files from disk on
/// every call. Prefer [`read_object_from_packs`] with pre-loaded [`CachedPack`]s
/// for repeated lookups.
#[allow(dead_code)]
pub fn read_pack_object_by_oid(objects_dir: &Path, oid: &[u8; 20]) -> Option<GitObject> {
    let pack_dir = objects_dir.join("pack");
    let entries = fs::read_dir(&pack_dir).ok()?;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("idx") {
            continue;
        }

        let index = PackIndex::load(&path)?;
        if let Some(offset) = index.find_offset(oid) {
            let pack_data = fs::read(&index.pack_path).ok()?;
            return read_pack_object(&pack_data, offset, &index, 0);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ofs_delta_offset_single_byte() {
        // Single byte, no continuation: value = 5
        let data = [0x05];
        let (val, consumed) = read_ofs_delta_offset(&data).unwrap();
        assert_eq!(val, 5);
        assert_eq!(consumed, 1);
    }

    #[test]
    fn ofs_delta_offset_multi_byte() {
        // Two bytes: first byte 0x80 | 0x01 = 0x81, second byte 0x05
        // value = ((1 + 1) << 7) | 5 = 256 + 5 = 261
        let data = [0x81, 0x05];
        let (val, consumed) = read_ofs_delta_offset(&data).unwrap();
        assert_eq!(val, 261);
        assert_eq!(consumed, 2);
    }

    #[test]
    fn size_varint_single_byte() {
        let data = [42];
        let (val, consumed) = read_size_varint(&data).unwrap();
        assert_eq!(val, 42);
        assert_eq!(consumed, 1);
    }

    #[test]
    fn size_varint_multi_byte() {
        // 0x80 | 0x01 = first byte, 0x02 = second byte
        // value = 1 | (2 << 7) = 1 + 256 = 257
        let data = [0x81, 0x02];
        let (val, consumed) = read_size_varint(&data).unwrap();
        assert_eq!(val, 257);
        assert_eq!(consumed, 2);
    }

    #[test]
    fn copy_instruction_full() {
        // cmd = 0x80 | 0x01 | 0x10 = offset byte 0, size byte 0
        // offset = 10, size = 5
        let cmd = 0x80 | 0x01 | 0x10;
        let data = [10, 5];
        let (offset, size, consumed) = decode_copy_instruction(cmd, &data).unwrap();
        assert_eq!(offset, 10);
        assert_eq!(size, 5);
        assert_eq!(consumed, 2);
    }

    #[test]
    fn copy_instruction_zero_size_means_65536() {
        // cmd = 0x80 | 0x01 = offset byte 0 only, no size bytes
        let cmd = 0x80 | 0x01;
        let data = [0];
        let (offset, size, consumed) = decode_copy_instruction(cmd, &data).unwrap();
        assert_eq!(offset, 0);
        assert_eq!(size, 0x10000);
        assert_eq!(consumed, 1);
    }

    #[test]
    fn apply_simple_copy_delta() {
        let base = b"hello world";

        // Build a delta that copies all of base.
        let mut delta = Vec::new();
        // Source size varint.
        delta.push(base.len() as u8);
        // Target size varint.
        delta.push(base.len() as u8);
        // Copy instruction: copy from offset 0, size 11.
        // cmd = 0x80 | 0x01 (offset byte 0) | 0x10 (size byte 0)
        delta.push(0x80 | 0x01 | 0x10);
        delta.push(0); // offset = 0
        delta.push(11); // size = 11

        let result = apply_delta(base, &delta).unwrap();
        assert_eq!(result, base);
    }

    #[test]
    fn apply_insert_delta() {
        let base = b"hello";
        let target = b"hello world";

        // Delta: copy "hello" from base, then insert " world".
        let mut delta = Vec::new();
        delta.push(5); // source size
        delta.push(11); // target size

        // Copy "hello" (offset 0, size 5).
        delta.push(0x80 | 0x01 | 0x10);
        delta.push(0); // offset
        delta.push(5); // size

        // Insert " world" (6 bytes).
        delta.push(6);
        delta.extend_from_slice(b" world");

        let result = apply_delta(base, &delta).unwrap();
        assert_eq!(result, target);
    }

    #[test]
    fn delta_target_size_extracted_correctly() {
        // Build a delta with source_size=5, target_size=11.
        let mut delta = Vec::new();
        delta.push(5); // source size varint (single byte)
        delta.push(11); // target size varint (single byte)
                        // (remaining delta instructions don't matter for size extraction)
        delta.push(0x80 | 0x01 | 0x10);
        delta.push(0);
        delta.push(5);
        delta.push(6);
        delta.extend_from_slice(b" world");

        let target_size = read_delta_target_size(&delta).unwrap();
        assert_eq!(target_size, 11);
    }

    #[test]
    fn delta_target_size_multi_byte_varint() {
        // source_size = 257 (two-byte varint: 0x81, 0x02)
        // target_size = 1000 (two-byte varint: 0xe8, 0x07)
        // 1000 = 0x3E8 → bits 6-0 = 0x68 | 0x80 = 0xE8, bits 13-7 = 0x07
        let delta = vec![0x81, 0x02, 0xe8, 0x07];
        let target_size = read_delta_target_size(&delta).unwrap();
        assert_eq!(target_size, 1000);
    }
}
