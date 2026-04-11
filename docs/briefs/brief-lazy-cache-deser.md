# Brief: Lazy Cache File Deserialization

## Problem

The flat file cache (`FlatFileCache`) reads and fully deserializes the 39MB `cache.bin` file at open time. The `CacheFile` struct contains `Vec<CacheFileEntry>`, where each entry has `path: String`, `hash: [u8; 8]`, and `data: Vec<u8>`. Deserializing 70K entries means 70K `String` allocations (paths) + 70K `Vec<u8>` allocations (postcard blobs) before any work begins.

This preload contributes ~100ms to the ~750ms overhead bucket in the warm case.

## Design

### Phase 1: Avoid redundant deserialization

Currently the preload:
1. Reads 39MB file into `Vec<u8>`
2. Deserializes `CacheFile` (70K `CacheFileEntry` structs with owned `String` paths and `Vec<u8>` data)
3. Builds `HashMap<String, CacheEntry>` from the entries — copying paths and data again

Step 2→3 is wasteful: we deserialize into `CacheFileEntry` only to immediately move the fields into `CacheEntry`. We can avoid the intermediate `CacheFile` struct by deserializing directly into the HashMap.

### Phase 2: Index-only preload (future)

Change the file format to include a fixed-size index section:

```
[8 bytes: magic]
[4 bytes: version]
[4 bytes: entry count]
[variable: schema_version (length-prefixed string)]
[variable: head_rev (Option<String>)]
[N × (path_offset: u32, path_len: u16, data_offset: u32, data_len: u32, hash: [u8; 8])]
[concatenated path bytes]
[concatenated data bytes]
```

At open: read file into memory (or mmap), parse the index header (just offsets + hashes), build `HashMap<&str, IndexEntry>` pointing into the buffer. Path strings and data blobs are borrowed from the buffer — **zero allocation**.

On `get_by_path`/`get_by_content`: index lookup → slice into the buffer → postcard-deserialize the data blob on demand.

**Memory:** Only the index (~2MB for 70K entries) + the raw file buffer (39MB, shared via reference counting or mmap). Individual entries are deserialized transiently during the parallel phase.

## Expected impact

Phase 1 (avoid redundant copies): ~100ms → ~60ms preload.
Phase 2 (index-only preload): ~100ms → ~10ms preload, but requires format change.

## Scope (Phase 1 only)

- `crates/store/src/flat_file.rs` — refactor `open()` to build HashMap directly from postcard stream without intermediate `CacheFile` struct

## Out of scope

- Phase 2 format change (separate brief when Phase 1 measurements warrant it)
- mmap-based zero-copy access
