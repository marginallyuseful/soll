use soll_store::segment::format::{
    Key, COMPRESSION_RAW, ENTRY_SIZE, FOOTER_SIZE, FORMAT_VERSION, HEADER_SIZE, MAGIC,
    TRAILER_MAGIC,
};
use soll_store::segment::reader::Segment;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use tempfile::TempDir;

fn write_segment_file(
    path: &Path,
    magic: &[u8; 4],
    version: u32,
    compression: u8,
    entries: &[(Key, &[u8])],
    trailer_magic: &[u8; 4],
) {
    let mut buf = Vec::new();

    buf.extend_from_slice(magic);
    buf.extend_from_slice(&version.to_le_bytes());
    buf.push(compression);
    buf.extend_from_slice(&[0u8; 3]);

    let mut payload_offset = HEADER_SIZE as u64;
    for (_, payload) in entries {
        buf.extend_from_slice(payload);
        payload_offset += payload.len() as u64;
    }

    let index_off = buf.len() as u64;
    for (key, payload) in entries {
        buf.extend_from_slice(key);
        let off = (HEADER_SIZE as u64)
            + entries
                .iter()
                .take_while(|(k, _)| k != key)
                .map(|(_, p)| p.len() as u64)
                .sum::<u64>();
        buf.extend_from_slice(&off.to_le_bytes());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    }

    let index_len = entries.len() * ENTRY_SIZE;
    buf.extend_from_slice(&index_off.to_le_bytes());
    buf.extend_from_slice(&(index_len as u64).to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    buf.extend_from_slice(trailer_magic);

    let mut f = File::create(path).unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();
}

#[test]
fn open_happy_path_two_entries() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("test.seg");

    let key1 = [1u8; 8];
    let payload1 = b"payload one";
    let key2 = [2u8; 8];
    let payload2 = b"payload two";

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION,
        COMPRESSION_RAW,
        &[(key1, payload1), (key2, payload2)],
        TRAILER_MAGIC,
    );

    let seg = Segment::open(&path)
        .unwrap()
        .expect("should parse valid segment");
    assert_eq!(seg.len(), 2);
    assert_eq!(seg.get(&key1), Some(&payload1[..]));
    assert_eq!(seg.get(&key2), Some(&payload2[..]));
}

#[test]
fn open_returns_none_on_bad_magic() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bad_magic.seg");

    let key1 = [1u8; 8];
    let payload1 = b"payload";

    write_segment_file(
        &path,
        b"XXXX",
        FORMAT_VERSION,
        COMPRESSION_RAW,
        &[(key1, payload1)],
        TRAILER_MAGIC,
    );

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for bad magic");
}

#[test]
fn open_returns_none_on_future_version() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("future_version.seg");

    let key1 = [1u8; 8];
    let payload1 = b"payload";

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION + 1,
        COMPRESSION_RAW,
        &[(key1, payload1)],
        TRAILER_MAGIC,
    );

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for future version");
}

#[test]
fn open_returns_none_on_unknown_compression() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("unknown_compression.seg");

    let key1 = [1u8; 8];
    let payload1 = b"payload";

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION,
        1,
        &[(key1, payload1)],
        TRAILER_MAGIC,
    );

    let result = Segment::open(&path).unwrap();
    assert!(
        result.is_none(),
        "should return None for unknown compression"
    );
}

#[test]
fn open_returns_none_on_missing_trailer() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing_trailer.seg");

    let mut buf = Vec::new();
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.push(COMPRESSION_RAW);
    buf.extend_from_slice(&[0u8; 3]);
    buf.extend_from_slice(b"some payload data");

    let mut f = File::create(&path).unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for missing footer");
}

#[test]
fn open_returns_none_on_bad_trailer_magic() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bad_trailer.seg");

    let key1 = [1u8; 8];
    let payload1 = b"payload";

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION,
        COMPRESSION_RAW,
        &[(key1, payload1)],
        b"ZZZZ",
    );

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for bad trailer magic");
}

#[test]
fn open_returns_none_on_truncated_index() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("truncated_index.seg");

    let mut buf = Vec::new();
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.push(COMPRESSION_RAW);
    buf.extend_from_slice(&[0u8; 3]);
    buf.extend_from_slice(b"payload data");

    let fake_index_off = HEADER_SIZE as u64;
    let fake_index_len = 1000u64;

    buf.extend_from_slice(&fake_index_off.to_le_bytes());
    buf.extend_from_slice(&fake_index_len.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(TRAILER_MAGIC);

    let mut f = File::create(&path).unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for truncated index");
}

#[test]
fn open_returns_none_on_truncated_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("truncated.seg");

    let buf = vec![0u8; FOOTER_SIZE - 1];

    let mut f = File::create(&path).unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();

    let result = Segment::open(&path).unwrap();
    assert!(result.is_none(), "should return None for truncated file");
}

#[test]
fn keys_iterator_yields_every_key() {
    use std::collections::HashSet;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("three_keys.seg");

    let key1 = [1u8; 8];
    let key2 = [2u8; 8];
    let key3 = [3u8; 8];

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION,
        COMPRESSION_RAW,
        &[(key1, b"one"), (key2, b"two"), (key3, b"three")],
        TRAILER_MAGIC,
    );

    let seg = Segment::open(&path).unwrap().expect("should parse");
    let keys: HashSet<Key> = seg.keys().copied().collect();
    assert_eq!(keys.len(), 3);
    assert!(keys.contains(&key1));
    assert!(keys.contains(&key2));
    assert!(keys.contains(&key3));
}

#[test]
fn get_returns_none_for_missing_key() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing_key.seg");

    let key1 = [1u8; 8];
    let unknown_key = [99u8; 8];

    write_segment_file(
        &path,
        MAGIC,
        FORMAT_VERSION,
        COMPRESSION_RAW,
        &[(key1, b"payload")],
        TRAILER_MAGIC,
    );

    let seg = Segment::open(&path).unwrap().expect("should parse");
    assert_eq!(seg.get(&unknown_key), None);
}
