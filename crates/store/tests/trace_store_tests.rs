use soll_store::trace_store::{
    deserialize_entry, read_all_entries, read_entry, remove_entry, serialize_entry, write_entry,
    InputKind, TraceEntry, TraceInput, TRACE_STORE_SCHEMA_VERSION,
};
use tempfile::TempDir;

fn entry(test: &str, hash: u8) -> TraceEntry {
    TraceEntry::new(
        test.to_string(),
        vec![
            TraceInput {
                path: "src/a.ts".to_string(),
                kinds: vec![InputKind::Module, InputKind::Read],
                hash: [hash; 8],
            },
            TraceInput {
                path: "src".to_string(),
                kinds: vec![InputKind::Readdir],
                hash: [hash.wrapping_add(1); 8],
            },
        ],
    )
}

#[test]
fn an_entry_round_trips_through_the_store() {
    let dir = TempDir::new().unwrap();
    let written = entry("test/a.test.ts", 7);
    write_entry(dir.path(), &written).unwrap();
    assert_eq!(
        read_entry(dir.path(), "test/a.test.ts").unwrap(),
        Some(written)
    );
}

#[test]
fn a_missing_entry_reads_as_none() {
    let dir = TempDir::new().unwrap();
    assert_eq!(read_entry(dir.path(), "test/a.test.ts").unwrap(), None);
    assert!(read_all_entries(dir.path()).unwrap().is_empty());
}

#[test]
fn a_second_write_replaces_the_first() {
    let dir = TempDir::new().unwrap();
    write_entry(dir.path(), &entry("test/a.test.ts", 1)).unwrap();
    let second = entry("test/a.test.ts", 2);
    write_entry(dir.path(), &second).unwrap();
    assert_eq!(
        read_entry(dir.path(), "test/a.test.ts").unwrap(),
        Some(second)
    );
    assert_eq!(read_all_entries(dir.path()).unwrap().len(), 1);
}

#[test]
fn remove_entry_deletes_the_entry_and_accepts_a_missing_one() {
    let dir = TempDir::new().unwrap();
    write_entry(dir.path(), &entry("test/a.test.ts", 1)).unwrap();
    remove_entry(dir.path(), "test/a.test.ts").unwrap();
    remove_entry(dir.path(), "test/a.test.ts").unwrap();
    assert_eq!(read_entry(dir.path(), "test/a.test.ts").unwrap(), None);
}

#[test]
fn read_all_entries_sorts_by_test_path() {
    let dir = TempDir::new().unwrap();
    for test in ["test/z.test.ts", "test/a.test.ts", "test/m.test.ts"] {
        write_entry(dir.path(), &entry(test, 1)).unwrap();
    }
    let tests: Vec<String> = read_all_entries(dir.path())
        .unwrap()
        .into_iter()
        .map(|entry| entry.test)
        .collect();
    assert_eq!(
        tests,
        vec!["test/a.test.ts", "test/m.test.ts", "test/z.test.ts"]
    );
}

#[test]
fn an_entry_with_another_schema_version_reads_as_none() {
    let mut stale = entry("test/a.test.ts", 1);
    stale.schema_version = TRACE_STORE_SCHEMA_VERSION + 1;
    let bytes = serialize_entry(&stale).unwrap();
    assert_eq!(deserialize_entry(&bytes).unwrap(), None);
}

#[test]
fn bytes_that_do_not_decode_are_an_error() {
    assert!(deserialize_entry(&[0xff, 0xff, 0xff]).is_err());
}
