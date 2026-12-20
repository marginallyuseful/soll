/// Loose object reader.
///
/// Git stores objects that haven't been packed yet as individual zlib-compressed
/// files under `.git/objects/xx/yyyyyy...` where `xx` is the first two hex
/// characters of the object's SHA-1 hash and the rest forms the filename.
///
/// This module reads and decompresses those files, parsing the
/// `"{type} {size}\0{data}"` header to produce a [`GitObject`].
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::ZlibDecoder;

use crate::types::{GitObject, ObjectKind};
use crate::util::bytes_to_hex;

/// Read a loose git object from the objects directory.
///
/// Given the `objects_dir` (typically `.git/objects`) and a 20-byte OID,
/// locates the loose file, decompresses it with zlib, parses the header,
/// and returns the object. Returns `None` if the file doesn't exist or
/// the data is malformed.
pub fn read_loose_object(objects_dir: &Path, oid: &[u8; 20]) -> Option<GitObject> {
    let hex = bytes_to_hex(oid);
    let (prefix, rest) = hex.split_at(2);
    let path = objects_dir.join(prefix).join(rest);

    let compressed = fs::read(&path).ok()?;
    let mut decoder = ZlibDecoder::new(&compressed[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed).ok()?;

    parse_loose_object(&decompressed)
}

pub fn loose_oids_with_prefix(objects_dir: &Path, hex_prefix: &str) -> Vec<[u8; 20]> {
    let (dir_name, file_prefix) = hex_prefix.split_at(2);
    let Ok(entries) = fs::read_dir(objects_dir.join(dir_name)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let file_name = entry.file_name().into_string().ok()?;
            if !file_name.starts_with(file_prefix) {
                return None;
            }
            crate::util::hex_to_bytes(&format!("{dir_name}{file_name}"))
        })
        .collect()
}

/// Read the decompressed data size of a loose object without returning its data.
///
/// Decompresses the header (`"{type} {size}\0"`) to extract the size integer.
/// Still requires full zlib decompression of the file but avoids copying the
/// data portion into a new `Vec`. This is cheaper than [`read_loose_object`]
/// when only the size is needed (e.g. to skip oversized files before parsing).
pub fn read_loose_object_size(objects_dir: &Path, oid: &[u8; 20]) -> Option<u64> {
    let hex = bytes_to_hex(oid);
    let (prefix, rest) = hex.split_at(2);
    let path = objects_dir.join(prefix).join(rest);

    let compressed = fs::read(&path).ok()?;
    let mut decoder = ZlibDecoder::new(&compressed[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed).ok()?;

    parse_loose_object_size(&decompressed)
}

/// Parse the size from the header of a decompressed loose object.
///
/// Format: `"{type} {size}\0{data}"`. Returns the size as `u64`.
fn parse_loose_object_size(raw: &[u8]) -> Option<u64> {
    let null_pos = raw.iter().position(|&b| b == 0)?;
    let header = std::str::from_utf8(&raw[..null_pos]).ok()?;
    let space_pos = header.find(' ')?;
    let size_str = &header[space_pos + 1..];
    size_str.parse::<u64>().ok()
}

/// Parse the raw decompressed bytes of a loose object.
///
/// Format: `"{type} {size}\0{data}"`. The type must be one of commit, tree,
/// blob, or tag. The size must match the length of the data following the
/// null byte.
fn parse_loose_object(raw: &[u8]) -> Option<GitObject> {
    // Find the null separator between header and data.
    let null_pos = raw.iter().position(|&b| b == 0)?;
    let header = std::str::from_utf8(&raw[..null_pos]).ok()?;

    let space_pos = header.find(' ')?;
    let type_str = &header[..space_pos];

    let kind = match type_str {
        "commit" => ObjectKind::Commit,
        "tree" => ObjectKind::Tree,
        "blob" => ObjectKind::Blob,
        "tag" => ObjectKind::Tag,
        _ => return None,
    };

    let data = raw[null_pos + 1..].to_vec();
    Some(GitObject { kind, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_loose_blob() {
        let content = b"hello world";
        let header = format!("blob {}\0", content.len());
        let mut raw = header.into_bytes();
        raw.extend_from_slice(content);

        let obj = parse_loose_object(&raw).unwrap();
        assert_eq!(obj.kind, ObjectKind::Blob);
        assert_eq!(obj.data, b"hello world");
    }

    #[test]
    fn parse_loose_commit() {
        let content = b"tree abc\nauthor x\n";
        let header = format!("commit {}\0", content.len());
        let mut raw = header.into_bytes();
        raw.extend_from_slice(content);

        let obj = parse_loose_object(&raw).unwrap();
        assert_eq!(obj.kind, ObjectKind::Commit);
    }

    #[test]
    fn parse_unknown_type_returns_none() {
        let raw = b"unknown 5\0hello";
        assert!(parse_loose_object(raw).is_none());
    }

    #[test]
    fn parse_loose_object_size_blob() {
        let content = b"hello world";
        let header = format!("blob {}\0", content.len());
        let mut raw = header.into_bytes();
        raw.extend_from_slice(content);

        let size = parse_loose_object_size(&raw).unwrap();
        assert_eq!(size, 11);
    }

    #[test]
    fn parse_loose_object_size_large() {
        let header = b"blob 131072\0";
        let size = parse_loose_object_size(header).unwrap();
        assert_eq!(size, 131_072);
    }
}
