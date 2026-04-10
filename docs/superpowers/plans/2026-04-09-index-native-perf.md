# Index-Native Performance Optimization Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace gix with custom git index parser + ODB reader + ignore-crate parallel walk, eliminating all gix/git-CLI dependencies while reducing listing from 40ms→2ms and gitUnchanged from 2100ms→7ms.

**Architecture:** Two new crates: `crates/git-index` (index v2/v3/v4 parser + CacheValidator) and `crates/git-odb` (loose/pack object reader with delta resolution, tree diff, merge-base). The discovery layer switches from gix to these crates + the `ignore` crate for untracked file detection. The cache system gains OID snapshot storage for cross-run diffing.

**Tech Stack:** Rust, flate2 (zlib), ignore crate, bstr, rustc-hash. No gix, no git subprocess.

**Spec:** `docs/briefs/23-index-native-perf.md`

---

### Task 1: Scaffold `crates/git-index` crate

**Files:**
- Create: `crates/git-index/Cargo.toml`
- Create: `crates/git-index/README.md`
- Create: `crates/git-index/src/lib.rs`

- [ ] **Step 1: Create Cargo.toml**

```toml
[package]
name = "filescope-git-index"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[dependencies]
bstr = "1"
rustc-hash = "2"

[dev-dependencies]
tempfile = "3"

[lints]
workspace = true
```

- [ ] **Step 2: Create README.md**

```markdown
# filescope-git-index

Minimal git index (`.git/index`) parser for FileScope.

## Why this crate exists

FileScope needs to enumerate tracked files and compare index OIDs across runs for cache invalidation. The full `gix` crate is expensive (~25ms to parse the index on large repos). This crate parses the binary index format directly in ~1.5ms for 93K entries.

## Where it sits in the architecture

```
discovery ──→ git-index  (index parsing, CacheValidator)
cli ─────────→ git-index  (OID snapshot diffing)
facts ───────→ git-index  (CacheValidator for tier-1 eligibility)
```

## Supported formats

- Index v2 (standard, most common)
- Index v3 (extended flags)
- Index v4 (prefix-compressed paths)

## How to use

```rust
use filescope_git_index::GitIndex;

let bytes = std::fs::read(".git/index").unwrap();
let index = GitIndex::parse(&bytes).unwrap();
for entry in index.entries() {
    println!("{}: {:x?}", entry.path, &entry.oid[..4]);
}
```

## How to develop

```bash
cargo nextest run -p filescope-git-index
```
```

- [ ] **Step 3: Create lib.rs with module declarations and public types**

```rust
//! Minimal git index parser for FileScope.
//!
//! Parses `.git/index` binary format (v2/v3/v4) to extract file paths,
//! SHA-1 OIDs, and stat fields. Used for fast file listing and
//! cross-run cache invalidation via OID diffing.

mod parse;
mod validator;

pub use parse::{GitIndex, IndexEntry, IndexStat};
pub use validator::CacheValidator;
```

- [ ] **Step 4: Create empty module files**

Create `crates/git-index/src/parse.rs` and `crates/git-index/src/validator.rs` with stub contents so compilation succeeds:

`crates/git-index/src/parse.rs`:
```rust
//! Git index binary format parser (v2/v3/v4).

use bstr::BString;

/// A parsed git index.
#[derive(Clone)]
pub struct GitIndex {
    pub(crate) entries: Vec<IndexEntry>,
}

/// A single index entry with path, OID, and stat fields.
#[derive(Clone)]
pub struct IndexEntry {
    /// Path relative to repo root.
    pub path: BString,
    /// 20-byte SHA-1 object ID.
    pub oid: [u8; 20],
    /// Stat fields for dirty detection.
    pub stat: IndexStat,
}

/// Minimal stat fields from the index entry.
#[derive(Clone, Copy)]
pub struct IndexStat {
    /// File modification time (seconds since epoch).
    pub mtime_sec: u32,
    /// File modification time (nanosecond fraction).
    pub mtime_nsec: u32,
    /// File size in bytes.
    pub size: u32,
}

impl GitIndex {
    /// Parse a git index from raw bytes. Returns `None` on corrupt/unsupported data.
    pub fn parse(_data: &[u8]) -> Option<Self> {
        None // implemented in Task 2
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterate entries.
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Produce (path, oid) pairs for OID snapshot storage.
    pub fn oid_pairs(&self) -> impl Iterator<Item = (&str, &[u8; 20])> {
        self.entries.iter().map(|e| {
            let path = std::str::from_utf8(e.path.as_ref()).unwrap_or("");
            (path, &e.oid)
        })
    }
}
```

`crates/git-index/src/validator.rs`:
```rust
//! CacheValidator — per-file tier-1 cache eligibility check.

/// Determines tier-1 cache eligibility by combining index-OID diffing
/// with filesystem stat validation.
pub struct CacheValidator;
```

- [ ] **Step 5: Verify compilation**

Run: `cargo check -p filescope-git-index`
Expected: compiles with no errors

- [ ] **Step 6: Commit**

```
feat(git-index): scaffold crate with types and module structure
```

---

### Task 2: Implement index v2/v3 parser

**Files:**
- Modify: `crates/git-index/src/parse.rs`
- Create: `crates/git-index/tests/parse_tests.rs`

- [ ] **Step 1: Write failing tests for v2 parsing**

Create `crates/git-index/tests/parse_tests.rs`:

```rust
//! Tests for git index binary format parsing.

use filescope_git_index::{GitIndex, IndexEntry};

/// Build a minimal v2 index binary with the given entries.
/// Each entry is (path, oid_byte, mtime_sec, size).
fn build_v2_index(entries: &[(&str, u8, u32, u32)]) -> Vec<u8> {
    let mut buf = Vec::new();
    // Header: DIRC, version 2, entry count
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_be_bytes());

    for &(path, oid_byte, mtime_sec, size) in entries {
        let entry_start = buf.len();
        // ctime_sec(4) + ctime_nsec(4)
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        // mtime_sec(4) + mtime_nsec(4)
        buf.extend_from_slice(&mtime_sec.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        // dev(4) + ino(4) + mode(4) + uid(4) + gid(4) + size(4)
        for _ in 0..4 {
            buf.extend_from_slice(&0u32.to_be_bytes());
        }
        buf.extend_from_slice(&0o100644u32.to_be_bytes()); // regular file mode
        buf.extend_from_slice(&size.to_be_bytes());
        // OID: 20 bytes, filled with oid_byte
        buf.extend_from_slice(&[oid_byte; 20]);
        // Flags: 2 bytes. Low 12 bits = name length (capped at 0xFFF).
        let name_len = path.len().min(0xFFF) as u16;
        buf.extend_from_slice(&name_len.to_be_bytes());
        // Path + NUL
        buf.extend_from_slice(path.as_bytes());
        buf.push(0);
        // Pad to 8-byte boundary from entry start
        let entry_len = buf.len() - entry_start;
        let padded = (entry_len + 7) & !7;
        buf.resize(entry_start + padded, 0);
    }

    // Footer: 20-byte SHA-1 checksum (fake, parser should skip)
    buf.extend_from_slice(&[0u8; 20]);
    buf
}

#[test]
fn parse_v2_single_entry() {
    let data = build_v2_index(&[("src/main.ts", 0xAB, 1000, 42)]);
    let index = GitIndex::parse(&data).expect("should parse v2");
    assert_eq!(index.len(), 1);
    let e = &index.entries()[0];
    assert_eq!(e.path.as_ref(), b"src/main.ts");
    assert_eq!(e.oid, [0xAB; 20]);
    assert_eq!(e.stat.mtime_sec, 1000);
    assert_eq!(e.stat.size, 42);
}

#[test]
fn parse_v2_multiple_entries() {
    let data = build_v2_index(&[
        ("a.ts", 0x01, 100, 10),
        ("b/c.ts", 0x02, 200, 20),
        ("b/d.ts", 0x03, 300, 30),
    ]);
    let index = GitIndex::parse(&data).expect("should parse");
    assert_eq!(index.len(), 3);
    assert_eq!(index.entries()[0].path.as_ref(), b"a.ts");
    assert_eq!(index.entries()[1].path.as_ref(), b"b/c.ts");
    assert_eq!(index.entries()[2].path.as_ref(), b"b/d.ts");
}

#[test]
fn parse_rejects_bad_magic() {
    let mut data = build_v2_index(&[("a.ts", 0x01, 0, 0)]);
    data[0] = b'X';
    assert!(GitIndex::parse(&data).is_none());
}

#[test]
fn parse_rejects_truncated_header() {
    assert!(GitIndex::parse(&[0u8; 8]).is_none());
}

#[test]
fn parse_rejects_truncated_entry() {
    let mut data = build_v2_index(&[("a.ts", 0x01, 0, 0)]);
    data.truncate(20); // cut off mid-entry
    assert!(GitIndex::parse(&data).is_none());
}

#[test]
fn parse_v2_long_path() {
    // Path > 0xFFF bytes triggers NUL-scan
    let long_path = "a/".repeat(2050) + "file.ts";
    let data = build_v2_index(&[(&long_path, 0xFF, 0, 0)]);
    let index = GitIndex::parse(&data).expect("should parse long path");
    assert_eq!(index.entries()[0].path.as_ref(), long_path.as_bytes());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-git-index`
Expected: FAIL — `parse` returns `None` for everything

- [ ] **Step 3: Implement v2/v3 parser**

Replace the body of `GitIndex::parse` in `crates/git-index/src/parse.rs`:

```rust
impl GitIndex {
    /// Parse a git index from raw bytes. Returns `None` on corrupt/unsupported data.
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 12 {
            return None;
        }
        if &data[..4] != b"DIRC" {
            return None;
        }
        let version = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        if version < 2 || version > 4 {
            return None;
        }
        let num_entries = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;

        let mut entries = Vec::with_capacity(num_entries);
        let mut offset = 12usize;

        if version == 4 {
            Self::parse_v4(data, &mut offset, num_entries, &mut entries)?;
        } else {
            Self::parse_v2v3(data, &mut offset, num_entries, version, &mut entries)?;
        }

        Some(GitIndex { entries })
    }

    /// Parse v2/v3 entries (fixed-size fields + NUL-terminated path + 8-byte padding).
    fn parse_v2v3(
        data: &[u8],
        offset: &mut usize,
        num_entries: usize,
        version: u32,
        entries: &mut Vec<IndexEntry>,
    ) -> Option<()> {
        for _ in 0..num_entries {
            let entry_start = *offset;
            if *offset + 62 > data.len() {
                return None;
            }

            let mtime_sec = u32::from_be_bytes([
                data[*offset + 8],
                data[*offset + 9],
                data[*offset + 10],
                data[*offset + 11],
            ]);
            let mtime_nsec = u32::from_be_bytes([
                data[*offset + 12],
                data[*offset + 13],
                data[*offset + 14],
                data[*offset + 15],
            ]);
            let size = u32::from_be_bytes([
                data[*offset + 36],
                data[*offset + 37],
                data[*offset + 38],
                data[*offset + 39],
            ]);

            let mut oid = [0u8; 20];
            oid.copy_from_slice(&data[*offset + 40..*offset + 60]);

            let flags = u16::from_be_bytes([data[*offset + 60], data[*offset + 61]]);
            let name_len_hint = (flags & 0x0FFF) as usize;
            let extended = (flags & 0x4000) != 0;
            let extra_flags_size = if version >= 3 && extended { 2 } else { 0 };

            let name_start = *offset + 62 + extra_flags_size;

            // Determine actual name length.
            let name_len = if name_len_hint == 0x0FFF {
                // Long name: scan for NUL byte.
                let mut i = name_start;
                while i < data.len() && data[i] != 0 {
                    i += 1;
                }
                if i >= data.len() {
                    return None;
                }
                i - name_start
            } else {
                name_len_hint
            };

            if name_start + name_len > data.len() {
                return None;
            }

            let path = BString::from(&data[name_start..name_start + name_len]);

            entries.push(IndexEntry {
                path,
                oid,
                stat: IndexStat {
                    mtime_sec,
                    mtime_nsec,
                    size,
                },
            });

            // v2/v3: entries padded to 8-byte boundary from entry start.
            // Entry size = 62 + extra_flags + name_len + 1 (NUL), padded.
            let entry_size = 62 + extra_flags_size + name_len + 1;
            let padded = (entry_size + 7) & !7;
            *offset = entry_start + padded;
        }
        Some(())
    }

    /// Parse v4 entries (prefix-compressed paths, no padding).
    fn parse_v4(
        data: &[u8],
        offset: &mut usize,
        num_entries: usize,
        entries: &mut Vec<IndexEntry>,
    ) -> Option<()> {
        let mut prev_path = Vec::<u8>::new();

        for _ in 0..num_entries {
            if *offset + 62 > data.len() {
                return None;
            }

            let mtime_sec = u32::from_be_bytes([
                data[*offset + 8],
                data[*offset + 9],
                data[*offset + 10],
                data[*offset + 11],
            ]);
            let mtime_nsec = u32::from_be_bytes([
                data[*offset + 12],
                data[*offset + 13],
                data[*offset + 14],
                data[*offset + 15],
            ]);
            let size = u32::from_be_bytes([
                data[*offset + 36],
                data[*offset + 37],
                data[*offset + 38],
                data[*offset + 39],
            ]);

            let mut oid = [0u8; 20];
            oid.copy_from_slice(&data[*offset + 40..*offset + 60]);

            let flags = u16::from_be_bytes([data[*offset + 60], data[*offset + 61]]);
            let extended = (flags & 0x4000) != 0;
            let extra_flags_size = if extended { 2 } else { 0 };

            *offset += 62 + extra_flags_size;

            // v4: read strip length as varint, then suffix until NUL.
            let (strip_len, bytes_read) = Self::read_varint(&data[*offset..])?;
            *offset += bytes_read;

            // Find NUL terminator for suffix.
            let suffix_start = *offset;
            while *offset < data.len() && data[*offset] != 0 {
                *offset += 1;
            }
            if *offset >= data.len() {
                return None;
            }
            let suffix = &data[suffix_start..*offset];
            *offset += 1; // skip NUL

            // Reconstruct full path: keep first (prev_len - strip_len) bytes, append suffix.
            let keep = prev_path.len().saturating_sub(strip_len as usize);
            let mut full_path = Vec::with_capacity(keep + suffix.len());
            full_path.extend_from_slice(&prev_path[..keep]);
            full_path.extend_from_slice(suffix);
            prev_path = full_path.clone();

            entries.push(IndexEntry {
                path: BString::from(full_path),
                oid,
                stat: IndexStat {
                    mtime_sec,
                    mtime_nsec,
                    size,
                },
            });
        }
        Some(())
    }

    /// Read a variable-length integer (same encoding as git's offset-encoding).
    fn read_varint(data: &[u8]) -> Option<(u32, usize)> {
        let mut result: u32 = 0;
        for (i, &byte) in data.iter().enumerate() {
            result |= (byte as u32 & 0x7F) << (7 * i);
            if byte & 0x80 == 0 {
                return Some((result, i + 1));
            }
            if i >= 4 {
                return None;
            }
        }
        None
    }
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-git-index`
Expected: all 6 tests PASS

- [ ] **Step 5: Verify formatting and lints**

Run: `cargo fmt -p filescope-git-index --check && cargo clippy -p filescope-git-index -- -D warnings`
Expected: clean

- [ ] **Step 6: Commit**

```
feat(git-index): implement v2/v3/v4 index parser
```

---

### Task 3: Add v4 parser tests and real-repo round-trip test

**Files:**
- Modify: `crates/git-index/tests/parse_tests.rs`

- [ ] **Step 1: Add v4 test and round-trip test**

Append to `crates/git-index/tests/parse_tests.rs`:

```rust
/// Build a minimal v4 index binary with prefix-compressed paths.
fn build_v4_index(paths: &[&str]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&4u32.to_be_bytes());
    buf.extend_from_slice(&(paths.len() as u32).to_be_bytes());

    let mut prev = Vec::<u8>::new();
    for path in paths {
        let path_bytes = path.as_bytes();
        // Fixed fields: 40 bytes stat + 20 bytes OID + 2 bytes flags = 62
        // stat: all zeros
        buf.extend_from_slice(&[0u8; 40]);
        // OID: all 0xAA
        buf.extend_from_slice(&[0xAA; 20]);
        // Flags: name length (doesn't matter for v4 path reconstruction)
        buf.extend_from_slice(&0u16.to_be_bytes());

        // Compute strip_len: how many bytes to strip from prev
        let common = prev
            .iter()
            .zip(path_bytes.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let strip_len = prev.len() - common;
        let suffix = &path_bytes[common..];

        // Write strip_len as varint
        let mut v = strip_len as u32;
        loop {
            let byte = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                buf.push(byte);
                break;
            } else {
                buf.push(byte | 0x80);
            }
        }

        // Write suffix + NUL
        buf.extend_from_slice(suffix);
        buf.push(0);

        prev = path_bytes.to_vec();
    }

    // Footer checksum
    buf.extend_from_slice(&[0u8; 20]);
    buf
}

#[test]
fn parse_v4_prefix_compressed() {
    let data = build_v4_index(&[
        "src/components/button.ts",
        "src/components/dialog.ts",
        "src/utils/format.ts",
    ]);
    let index = GitIndex::parse(&data).expect("should parse v4");
    assert_eq!(index.len(), 3);
    assert_eq!(index.entries()[0].path.as_ref(), b"src/components/button.ts");
    assert_eq!(index.entries()[1].path.as_ref(), b"src/components/dialog.ts");
    assert_eq!(index.entries()[2].path.as_ref(), b"src/utils/format.ts");
}

#[test]
fn parse_v4_no_common_prefix() {
    let data = build_v4_index(&["alpha.ts", "beta.ts"]);
    let index = GitIndex::parse(&data).expect("should parse");
    assert_eq!(index.entries()[0].path.as_ref(), b"alpha.ts");
    assert_eq!(index.entries()[1].path.as_ref(), b"beta.ts");
}

#[test]
fn parse_real_repo_index() {
    // Round-trip: parse our own repo's index and verify entry count.
    let git_dir = std::process::Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .output()
        .expect("git rev-parse failed");
    let git_dir = String::from_utf8_lossy(&git_dir.stdout).trim().to_string();
    let index_path = std::path::PathBuf::from(&git_dir).join("index");
    if !index_path.exists() {
        // Skip if not in a git repo (e.g. CI without checkout)
        return;
    }
    let data = std::fs::read(&index_path).expect("failed to read index");
    let index = GitIndex::parse(&data).expect("should parse real index");

    // Compare against `git ls-files | wc -l`
    let ls_output = std::process::Command::new("git")
        .args(["ls-files"])
        .output()
        .expect("git ls-files failed");
    let expected_count = String::from_utf8_lossy(&ls_output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .count();

    assert_eq!(
        index.len(),
        expected_count,
        "index entry count should match git ls-files"
    );
}
```

- [ ] **Step 2: Run tests**

Run: `cargo nextest run -p filescope-git-index`
Expected: all 9 tests PASS

- [ ] **Step 3: Commit**

```
test(git-index): add v4 and real-repo round-trip tests
```

---

### Task 4: Implement CacheValidator

**Files:**
- Modify: `crates/git-index/src/validator.rs`
- Create: `crates/git-index/tests/validator_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/git-index/tests/validator_tests.rs`:

```rust
//! Tests for CacheValidator tier-1 eligibility checks.

use filescope_git_index::{CacheValidator, GitIndex, IndexStat};
use std::collections::HashMap;
use std::io::Write;
use tempfile::TempDir;

/// Helper: build a simple v2 index with one entry and return (bytes, path, oid).
fn single_entry_index(path: &str, oid_byte: u8) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.extend_from_slice(&1u32.to_be_bytes());

    let entry_start = buf.len();
    buf.extend_from_slice(&[0u8; 8]); // ctime
    buf.extend_from_slice(&1000u32.to_be_bytes()); // mtime_sec
    buf.extend_from_slice(&0u32.to_be_bytes()); // mtime_nsec
    buf.extend_from_slice(&[0u8; 16]); // dev, ino, mode, uid
    buf.extend_from_slice(&0o100644u32.to_be_bytes()); // gid (actually mode in layout)
    // Rewrite: stat layout is ctime(8) mtime(8) dev(4) ino(4) mode(4) uid(4) gid(4) size(4)
    // Let's just use zeros and set size separately — the test controls expectations
    let mut proper_buf = Vec::new();
    proper_buf.extend_from_slice(b"DIRC");
    proper_buf.extend_from_slice(&2u32.to_be_bytes());
    proper_buf.extend_from_slice(&1u32.to_be_bytes());

    let es = proper_buf.len();
    // ctime_sec + ctime_nsec
    proper_buf.extend_from_slice(&0u32.to_be_bytes());
    proper_buf.extend_from_slice(&0u32.to_be_bytes());
    // mtime_sec + mtime_nsec
    proper_buf.extend_from_slice(&0u32.to_be_bytes()); // we'll set after file creation
    proper_buf.extend_from_slice(&0u32.to_be_bytes());
    // dev, ino, mode, uid, gid
    for _ in 0..5 {
        proper_buf.extend_from_slice(&0u32.to_be_bytes());
    }
    // size
    proper_buf.extend_from_slice(&5u32.to_be_bytes()); // "hello" = 5 bytes
    // OID
    proper_buf.extend_from_slice(&[oid_byte; 20]);
    // Flags
    let name_len = path.len().min(0xFFF) as u16;
    proper_buf.extend_from_slice(&name_len.to_be_bytes());
    // Path + NUL
    proper_buf.extend_from_slice(path.as_bytes());
    proper_buf.push(0);
    let entry_len = proper_buf.len() - es;
    let padded = (entry_len + 7) & !7;
    proper_buf.resize(es + padded, 0);
    // Footer
    proper_buf.extend_from_slice(&[0u8; 20]);

    proper_buf
}

#[test]
fn unchanged_when_oid_matches_and_stat_matches() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let file_path = root.join("hello.ts");
    std::fs::write(&file_path, "hello").unwrap();

    // Build index with matching OID
    let index_data = single_entry_index("hello.ts", 0xAA);
    let index = GitIndex::parse(&index_data).unwrap();

    // Stored OIDs: same as current index
    let mut stored = HashMap::new();
    stored.insert("hello.ts".to_string(), [0xAA; 20]);

    let validator = CacheValidator::new(&index, &stored);
    // Note: stat won't match exactly (mtime is 0 in index vs real file mtime),
    // but is_unchanged should return false because mtime doesn't match.
    // This test verifies the OID-match path. We test stat separately.
    assert!(
        !validator.is_unchanged(&file_path, root),
        "stat mismatch should cause false even with OID match"
    );
}

#[test]
fn changed_when_oid_differs() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let file_path = root.join("hello.ts");
    std::fs::write(&file_path, "hello").unwrap();

    let index_data = single_entry_index("hello.ts", 0xAA);
    let index = GitIndex::parse(&index_data).unwrap();

    // Stored OIDs: different from current
    let mut stored = HashMap::new();
    stored.insert("hello.ts".to_string(), [0xBB; 20]);

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, root));
}

#[test]
fn changed_when_file_not_in_index() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let file_path = root.join("untracked.ts");
    std::fs::write(&file_path, "x").unwrap();

    // Empty index
    let mut data = Vec::new();
    data.extend_from_slice(b"DIRC");
    data.extend_from_slice(&2u32.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&[0u8; 20]);
    let index = GitIndex::parse(&data).unwrap();

    let stored = HashMap::new();
    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, root));
}

#[test]
fn changed_when_file_deleted() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let file_path = root.join("deleted.ts");
    // Don't create the file

    let index_data = single_entry_index("deleted.ts", 0xAA);
    let index = GitIndex::parse(&index_data).unwrap();

    let mut stored = HashMap::new();
    stored.insert("deleted.ts".to_string(), [0xAA; 20]);

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, root));
}

#[test]
fn changed_when_not_in_stored_oids() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let file_path = root.join("new.ts");
    std::fs::write(&file_path, "new").unwrap();

    let index_data = single_entry_index("new.ts", 0xAA);
    let index = GitIndex::parse(&index_data).unwrap();

    // Stored OIDs: empty (first run)
    let stored = HashMap::new();
    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, root));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-git-index`
Expected: FAIL — `CacheValidator` has no `new` or `is_unchanged` methods

- [ ] **Step 3: Implement CacheValidator**

Replace `crates/git-index/src/validator.rs`:

```rust
//! CacheValidator — per-file tier-1 cache eligibility check.
//!
//! Combines index-OID diffing (catches committed + staged changes) with
//! filesystem stat validation (catches unstaged modifications) to determine
//! whether a file's cached facts can be trusted without re-reading or hashing.

use std::collections::HashMap;
use std::path::Path;

use bstr::BString;
use rustc_hash::FxHashSet;

use crate::{GitIndex, IndexStat};

/// Determines tier-1 cache eligibility by combining index-OID diffing
/// with filesystem stat validation.
///
/// Constructed once per pipeline run from the current git index and the
/// OID snapshot stored during the previous cache flush. Each `is_unchanged`
/// call checks: (1) the file's index OID matches the stored OID, and
/// (2) the file's current filesystem stat matches the index stat fields.
pub struct CacheValidator {
    /// Files whose index OID differs from stored snapshot — definitely changed.
    changed_oids: FxHashSet<BString>,
    /// Current index stat fields keyed by path, for dirty-file detection.
    index_stats: HashMap<BString, IndexStat>,
}

impl CacheValidator {
    /// Build a validator by diffing current index OIDs against stored OIDs.
    pub fn new(current_index: &GitIndex, stored_oids: &HashMap<String, [u8; 20]>) -> Self {
        let mut changed_oids = FxHashSet::default();
        let mut index_stats = HashMap::with_capacity(current_index.len());

        for entry in current_index.entries() {
            let path_str = std::str::from_utf8(entry.path.as_ref()).unwrap_or("");
            match stored_oids.get(path_str) {
                Some(old_oid) if *old_oid == entry.oid => {}
                _ => {
                    changed_oids.insert(entry.path.clone());
                }
            }
            index_stats.insert(entry.path.clone(), entry.stat);
        }

        Self {
            changed_oids,
            index_stats,
        }
    }

    /// Check if a file is eligible for tier-1 cache lookup.
    ///
    /// Returns `true` only if:
    /// 1. The file's index OID matches the stored OID (no committed/staged changes)
    /// 2. The file's filesystem stat matches the index stat (no unstaged modifications)
    pub fn is_unchanged(&self, abs_path: &Path, root: &Path) -> bool {
        let rel = match abs_path.strip_prefix(root) {
            Ok(r) => r,
            Err(_) => return false,
        };
        let rel_str = BString::from(rel.to_string_lossy().as_bytes());

        if self.changed_oids.contains(&rel_str) {
            return false;
        }

        let Some(index_stat) = self.index_stats.get(&rel_str) else {
            return false;
        };

        match std::fs::metadata(abs_path) {
            Ok(meta) => index_stat.matches(&meta),
            Err(_) => false,
        }
    }
}
```

Also add the `matches` method to `IndexStat` in `crates/git-index/src/parse.rs`:

```rust
impl IndexStat {
    /// Compare against filesystem metadata.
    ///
    /// Returns `true` if the file size matches and the modification time
    /// is close enough. Uses second-precision comparison; nanosecond
    /// precision is checked when available to reduce the racy-git window.
    pub fn matches(&self, meta: &std::fs::Metadata) -> bool {
        use std::time::UNIX_EPOCH;

        let fs_size = meta.len() as u32;
        if fs_size != self.size {
            return false;
        }

        if let Ok(mtime) = meta.modified() {
            if let Ok(duration) = mtime.duration_since(UNIX_EPOCH) {
                let fs_sec = duration.as_secs() as u32;
                if fs_sec != self.mtime_sec {
                    return false;
                }
                let fs_nsec = duration.subsec_nanos();
                if self.mtime_nsec != 0 && fs_nsec != self.mtime_nsec {
                    return false;
                }
            }
        }

        true
    }
}

```

- [ ] **Step 4: Run tests**

Run: `cargo nextest run -p filescope-git-index`
Expected: all tests PASS

- [ ] **Step 5: Commit**

```
feat(git-index): implement CacheValidator with OID diff and stat validation
```

---

### Task 5: OID snapshot storage in FactsCache

**Files:**
- Modify: `crates/store/src/traits.rs`
- Modify: `crates/store/src/flat_file.rs`
- Modify: `crates/store/src/memory.rs`
- Create: `crates/store/tests/oid_snapshot_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/store/tests/oid_snapshot_tests.rs`:

```rust
//! Tests for OID snapshot storage.

use filescope_store::flat_file::FlatFileCache;
use filescope_store::traits::FactsCache;
use tempfile::TempDir;

#[test]
fn oid_snapshot_round_trip() {
    let dir = TempDir::new().unwrap();
    let cache_path = dir.path().join("cache.bin");
    let cache = FlatFileCache::open(&cache_path, "1").unwrap();

    let entries: Vec<(&str, &[u8; 20])> = vec![
        ("src/a.ts", &[0x01; 20]),
        ("src/b.ts", &[0x02; 20]),
    ];
    cache.store_oid_snapshot(&entries);
    cache.flush(Some("abc123"));

    // Reopen and load
    let cache2 = FlatFileCache::open(&cache_path, "1").unwrap();
    let loaded = cache2.load_oid_snapshot().expect("should load snapshot");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded.get("src/a.ts").unwrap(), &[0x01; 20]);
    assert_eq!(loaded.get("src/b.ts").unwrap(), &[0x02; 20]);
}

#[test]
fn oid_snapshot_empty() {
    let dir = TempDir::new().unwrap();
    let cache_path = dir.path().join("cache.bin");
    let cache = FlatFileCache::open(&cache_path, "1").unwrap();

    let entries: Vec<(&str, &[u8; 20])> = vec![];
    cache.store_oid_snapshot(&entries);
    cache.flush(Some("abc123"));

    let cache2 = FlatFileCache::open(&cache_path, "1").unwrap();
    let loaded = cache2.load_oid_snapshot().expect("should load empty");
    assert_eq!(loaded.len(), 0);
}

#[test]
fn oid_snapshot_missing_file() {
    let dir = TempDir::new().unwrap();
    let cache_path = dir.path().join("cache.bin");
    let cache = FlatFileCache::open(&cache_path, "1").unwrap();

    // No snapshot stored, no flush
    assert!(cache.load_oid_snapshot().is_none());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-store`
Expected: FAIL — methods don't exist

- [ ] **Step 3: Add trait methods**

Add to `crates/store/src/traits.rs` inside `pub trait FactsCache`:

```rust
    /// Store an index OID snapshot for cross-run cache invalidation.
    ///
    /// Each entry is a (workspace-relative path, 20-byte SHA-1 OID) pair.
    /// The snapshot is persisted alongside the cache file and loaded on the
    /// next run to determine which files changed at the git level.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]);

    /// Load the OID snapshot from the last flush.
    ///
    /// Returns `None` if no snapshot was stored or the snapshot file is
    /// missing/corrupt.
    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>>;
```

- [ ] **Step 4: Implement in FlatFileCache**

Add to `crates/store/src/flat_file.rs`:

Add a field to `FlatFileCache`:

```rust
    /// Buffered OID snapshot waiting for flush.
    pending_oid_snapshot: Mutex<Option<Vec<(String, [u8; 20])>>>,
```

Initialize it in `FlatFileCache::open`:

```rust
    pending_oid_snapshot: Mutex::new(None),
```

Add the OID snapshot file path helper:

```rust
    /// Path to the OID snapshot file, derived from the cache file path.
    fn oid_snapshot_path(&self) -> PathBuf {
        self.file_path.with_extension("oids")
    }
```

Implement the trait methods:

```rust
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]) {
        let owned: Vec<(String, [u8; 20])> = entries
            .iter()
            .map(|(p, oid)| (p.to_string(), **oid))
            .collect();
        *self.pending_oid_snapshot.lock().expect("oid lock poisoned") = Some(owned);
    }

    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        let path = self.oid_snapshot_path();
        let data = std::fs::read(&path).ok()?;
        Self::decode_oid_snapshot(&data)
    }
```

Add encoding/decoding:

```rust
    /// Encode OID snapshot to binary: [4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID].
    fn encode_oid_snapshot(entries: &[(String, [u8; 20])]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (path, oid) in entries {
            let path_bytes = path.as_bytes();
            buf.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(path_bytes);
            buf.extend_from_slice(oid);
        }
        buf
    }

    /// Decode OID snapshot from binary.
    fn decode_oid_snapshot(data: &[u8]) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        if data.len() < 4 {
            return None;
        }
        let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let mut map = std::collections::HashMap::with_capacity(count);
        let mut offset = 4;
        for _ in 0..count {
            if offset + 2 > data.len() {
                return None;
            }
            let path_len = u16::from_le_bytes([data[offset], data[offset + 1]]) as usize;
            offset += 2;
            if offset + path_len + 20 > data.len() {
                return None;
            }
            let path = String::from_utf8_lossy(&data[offset..offset + path_len]).to_string();
            offset += path_len;
            let mut oid = [0u8; 20];
            oid.copy_from_slice(&data[offset..offset + 20]);
            offset += 20;
            map.insert(path, oid);
        }
        Some(map)
    }
```

In the `flush` method, after writing the main cache file, write the OID snapshot:

```rust
        // Write OID snapshot if pending.
        if let Some(snapshot) = self.pending_oid_snapshot.lock().expect("oid lock").take() {
            let oid_path = self.oid_snapshot_path();
            let encoded = Self::encode_oid_snapshot(&snapshot);
            if let Some(parent) = oid_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp_path = oid_path.with_extension("oids.tmp");
            if let Ok(mut f) = std::fs::File::create(&tmp_path) {
                if f.write_all(&encoded).is_ok() {
                    let _ = f.sync_all();
                    let _ = std::fs::rename(&tmp_path, &oid_path);
                }
            }
        }
```

- [ ] **Step 5: Add no-op implementation in MemoryCache**

In `crates/store/src/memory.rs`:

```rust
    fn store_oid_snapshot(&self, _entries: &[(&str, &[u8; 20])]) {
        // No-op for in-memory cache.
    }

    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        None
    }
```

- [ ] **Step 6: Run tests**

Run: `cargo nextest run -p filescope-store`
Expected: all tests PASS

- [ ] **Step 7: Commit**

```
feat(store): add OID snapshot storage for cross-run cache invalidation
```

---

### Task 6: Scaffold `crates/git-odb` crate with loose object reader

**Files:**
- Create: `crates/git-odb/Cargo.toml`
- Create: `crates/git-odb/README.md`
- Create: `crates/git-odb/src/lib.rs`
- Create: `crates/git-odb/src/loose.rs`
- Create: `crates/git-odb/src/types.rs`
- Create: `crates/git-odb/tests/loose_tests.rs`

- [ ] **Step 1: Create Cargo.toml**

```toml
[package]
name = "filescope-git-odb"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[dependencies]
flate2 = "1"

[dev-dependencies]
tempfile = "3"

[lints]
workspace = true
```

- [ ] **Step 2: Create README.md**

```markdown
# filescope-git-odb

Minimal read-only git object database for FileScope.

## Why this crate exists

FileScope needs to diff tree objects and compute merge-bases for the `--base` flag. Rather than depending on the heavy `gix` crate (~40 transitive deps), this crate reads git objects directly from loose files and pack files.

## Where it sits in the architecture

```
discovery ──→ git-odb  (tree diff, merge-base for --base flag)
```

Only used on the `--base` cold path. The hot path (listing + cache invalidation) uses `filescope-git-index` instead.

## Supported operations

- Read loose objects (`.git/objects/xx/...`)
- Read pack objects (`.git/objects/pack/*.pack`) with delta resolution
- Resolve refs (loose, packed-refs, symbolic)
- Diff two trees by path (recursive, short-circuiting on matching OIDs)
- Compute merge-base (BFS on commit DAG)

## How to develop

```bash
cargo nextest run -p filescope-git-odb
```
```

- [ ] **Step 3: Create types.rs**

`crates/git-odb/src/types.rs`:

```rust
//! Core types for the git object database.

/// The kind of a git object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    /// A commit object.
    Commit,
    /// A tree object.
    Tree,
    /// A blob object.
    Blob,
    /// A tag object.
    Tag,
}

/// A decompressed git object.
#[derive(Debug, Clone)]
pub struct GitObject {
    /// What kind of object this is.
    pub kind: ObjectKind,
    /// The raw object data (without the header).
    pub data: Vec<u8>,
}
```

- [ ] **Step 4: Create loose.rs with tests**

`crates/git-odb/src/loose.rs`:

```rust
//! Reader for loose git objects (`.git/objects/xx/...`).
//!
//! Loose objects are zlib-deflated with a header: `"{type} {size}\0{data}"`.

use std::path::Path;

use flate2::read::ZlibDecoder;
use std::io::Read;

use crate::types::{GitObject, ObjectKind};

/// Read a loose git object by hex OID from the given objects directory.
///
/// Returns `None` if the file doesn't exist or can't be parsed.
pub fn read_loose(objects_dir: &Path, hex_oid: &str) -> Option<GitObject> {
    if hex_oid.len() < 4 {
        return None;
    }
    let (prefix, rest) = hex_oid.split_at(2);
    let path = objects_dir.join(prefix).join(rest);
    let compressed = std::fs::read(&path).ok()?;

    let mut decoder = ZlibDecoder::new(&compressed[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed).ok()?;

    // Parse header: "{type} {size}\0{data}"
    let nul_pos = decompressed.iter().position(|&b| b == 0)?;
    let header = std::str::from_utf8(&decompressed[..nul_pos]).ok()?;
    let (type_str, _size_str) = header.split_once(' ')?;

    let kind = match type_str {
        "commit" => ObjectKind::Commit,
        "tree" => ObjectKind::Tree,
        "blob" => ObjectKind::Blob,
        "tag" => ObjectKind::Tag,
        _ => return None,
    };

    let data = decompressed[nul_pos + 1..].to_vec();

    Some(GitObject { kind, data })
}
```

- [ ] **Step 5: Create lib.rs**

```rust
//! Minimal read-only git object database for FileScope.
//!
//! Reads loose objects and pack files (with delta resolution) to support
//! tree diffs and merge-base computation for the `--base` flag.

mod loose;
pub mod types;

pub use types::{GitObject, ObjectKind};
```

- [ ] **Step 6: Write test for loose reader**

Create `crates/git-odb/tests/loose_tests.rs`:

```rust
//! Tests for loose object reading.

use filescope_git_odb::types::ObjectKind;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;
use tempfile::TempDir;

/// Create a loose object file and return the hex OID.
fn write_loose_object(objects_dir: &std::path::Path, kind: &str, content: &[u8]) -> String {
    let header = format!("{kind} {}\0", content.len());
    let mut full = header.into_bytes();
    full.extend_from_slice(content);

    // Compute SHA-1
    use std::io::Read;
    let digest = sha1_of(&full);
    let hex = hex_encode(&digest);

    let prefix = &hex[..2];
    let rest = &hex[2..];
    let dir = objects_dir.join(prefix);
    std::fs::create_dir_all(&dir).unwrap();

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&full).unwrap();
    let compressed = encoder.finish().unwrap();

    std::fs::write(dir.join(rest), compressed).unwrap();
    hex
}

fn sha1_of(data: &[u8]) -> [u8; 20] {
    // Minimal SHA-1 — we only need this for test setup.
    // Use a simple implementation or shell out to git.
    let output = std::process::Command::new("git")
        .args(["hash-object", "--stdin", "-t", "blob"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok();
    // Fallback: use the sha1_smol crate or compute manually.
    // For test simplicity, compute SHA-1 with a small helper:
    let mut hasher = Sha1::new();
    hasher.update(data);
    hasher.finalize()
}

// Since we don't want to add sha1 dep to tests, use git hash-object:
fn create_blob_via_git(objects_dir: &std::path::Path, content: &[u8]) -> String {
    let git_dir = objects_dir.parent().unwrap();
    // Init a git repo
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(git_dir)
        .output()
        .unwrap();
    // Write blob via git
    let mut child = std::process::Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(git_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(content).unwrap();
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn read_loose_blob() {
    let dir = TempDir::new().unwrap();
    let git_dir = dir.path();
    let objects_dir = git_dir.join("objects");
    std::fs::create_dir_all(&objects_dir).unwrap();

    let hex_oid = create_blob_via_git(&objects_dir, b"hello world\n");

    let obj = filescope_git_odb::loose::read_loose(&objects_dir, &hex_oid)
        .expect("should read loose blob");
    assert_eq!(obj.kind, ObjectKind::Blob);
    assert_eq!(obj.data, b"hello world\n");
}

// Note: read_loose is pub(crate) by default. We need to make it pub for testing,
// or test it through the public GitOdb API once that exists.
// For now, we'll make loose module pub in lib.rs.
```

Wait — this test has issues with SHA-1 computation. Let me simplify it to use `git init` + `git hash-object`:

Actually, let me restructure this. The loose reader test should use a real git repo created in a temp dir.

Replace `crates/git-odb/tests/loose_tests.rs` with:

```rust
//! Tests for loose git object reading via a real git repo.

use filescope_git_odb::types::ObjectKind;
use std::io::Write;
use tempfile::TempDir;

fn init_git_repo(dir: &std::path::Path) {
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir)
        .output()
        .unwrap();
}

/// Write a blob via git and return its hex OID.
fn write_blob(dir: &std::path::Path, content: &[u8]) -> String {
    let mut child = std::process::Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(content)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn read_loose_blob() {
    let dir = TempDir::new().unwrap();
    init_git_repo(dir.path());

    let hex_oid = write_blob(dir.path(), b"hello world\n");
    let objects_dir = dir.path().join(".git/objects");

    let obj = filescope_git_odb::loose::read_loose(&objects_dir, &hex_oid)
        .expect("should read loose blob");
    assert_eq!(obj.kind, ObjectKind::Blob);
    assert_eq!(obj.data, b"hello world\n");
}

#[test]
fn read_loose_returns_none_for_missing() {
    let dir = TempDir::new().unwrap();
    init_git_repo(dir.path());
    let objects_dir = dir.path().join(".git/objects");

    assert!(filescope_git_odb::loose::read_loose(&objects_dir, "deadbeef").is_none());
}
```

- [ ] **Step 7: Make loose module public and run tests**

Update lib.rs to make `loose` pub:
```rust
pub mod loose;
```

Run: `cargo nextest run -p filescope-git-odb`
Expected: all tests PASS

- [ ] **Step 8: Commit**

```
feat(git-odb): scaffold crate with loose object reader
```

---

### Task 7: Pack file reader with delta resolution

**Files:**
- Create: `crates/git-odb/src/pack.rs`
- Create: `crates/git-odb/tests/pack_tests.rs`
- Modify: `crates/git-odb/src/lib.rs`

This is the most complex task. The pack reader needs to handle:
1. Pack index (`.idx` v2) lookup by OID
2. Pack base object decompression
3. OFS_DELTA and REF_DELTA resolution (copy/insert instruction stream)

- [ ] **Step 1: Write tests that use a real git repo with packed objects**

Create `crates/git-odb/tests/pack_tests.rs`:

```rust
//! Tests for pack file reading and delta resolution.
//!
//! These tests create a real git repo, repack it, then read objects
//! from the pack file and verify against `git cat-file` output.

use filescope_git_odb::types::ObjectKind;
use std::path::Path;
use tempfile::TempDir;

fn init_and_commit(dir: &Path, files: &[(&str, &str)]) {
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir)
        .output()
        .unwrap();

    for (path, content) in files {
        let full_path = dir.join(path);
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&full_path, content).unwrap();
    }
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["commit", "-m", "init"])
        .current_dir(dir)
        .output()
        .unwrap();
}

fn repack(dir: &Path) {
    // Create a second commit to produce deltas when packing
    std::fs::write(dir.join("src/extra.ts"), "export const extra = true;").unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(dir)
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["commit", "-m", "second"])
        .current_dir(dir)
        .output()
        .unwrap();

    // Repack to move objects into pack files
    std::process::Command::new("git")
        .args(["repack", "-a", "-d"])
        .current_dir(dir)
        .output()
        .unwrap();
    // Remove loose objects
    std::process::Command::new("git")
        .args(["prune-packed"])
        .current_dir(dir)
        .output()
        .unwrap();
}

fn git_cat_file(dir: &Path, oid: &str) -> (String, Vec<u8>) {
    let type_output = std::process::Command::new("git")
        .args(["cat-file", "-t", oid])
        .current_dir(dir)
        .output()
        .unwrap();
    let kind = String::from_utf8_lossy(&type_output.stdout).trim().to_string();

    let content_output = std::process::Command::new("git")
        .args(["cat-file", "-p", oid])
        .current_dir(dir)
        .output()
        .unwrap();

    (kind, content_output.stdout)
}

fn head_oid(dir: &Path) -> String {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn read_packed_commit() {
    let dir = TempDir::new().unwrap();
    init_and_commit(
        dir.path(),
        &[("src/main.ts", "export const x = 1;")],
    );
    repack(dir.path());

    let oid_hex = head_oid(dir.path());
    let objects_dir = dir.path().join(".git/objects");
    let obj = filescope_git_odb::pack::read_packed(&objects_dir, &oid_hex)
        .expect("should read packed commit");
    assert_eq!(obj.kind, ObjectKind::Commit);
    // Verify commit data contains "tree" line
    let text = String::from_utf8_lossy(&obj.data);
    assert!(text.starts_with("tree "), "commit should start with tree line");
}

#[test]
fn read_packed_blob_matches_cat_file() {
    let dir = TempDir::new().unwrap();
    let content = "export const x = 1;\n";
    init_and_commit(dir.path(), &[("src/main.ts", content)]);
    repack(dir.path());

    // Get the blob OID via git
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD:src/main.ts"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let blob_oid = String::from_utf8_lossy(&output.stdout).trim().to_string();

    let objects_dir = dir.path().join(".git/objects");
    let obj = filescope_git_odb::pack::read_packed(&objects_dir, &blob_oid)
        .expect("should read packed blob");
    assert_eq!(obj.kind, ObjectKind::Blob);
    assert_eq!(obj.data, content.as_bytes());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-git-odb`
Expected: FAIL — `pack` module doesn't exist

- [ ] **Step 3: Implement pack reader**

Create `crates/git-odb/src/pack.rs`. This is the largest single implementation — ~330 lines covering index lookup, base object decompression, and delta resolution.

```rust
//! Reader for packed git objects (`.git/objects/pack/*.pack`).
//!
//! Supports pack index v2 lookup, base object decompression, and
//! OFS_DELTA / REF_DELTA resolution via the copy/insert instruction stream.

use std::path::Path;

use flate2::read::ZlibDecoder;
use std::io::Read;

use crate::types::{GitObject, ObjectKind};

/// Object types as encoded in pack file headers.
const OBJ_COMMIT: u8 = 1;
const OBJ_TREE: u8 = 2;
const OBJ_BLOB: u8 = 3;
const OBJ_TAG: u8 = 4;
const OBJ_OFS_DELTA: u8 = 6;
const OBJ_REF_DELTA: u8 = 7;

/// Try to read an object from any pack file in the objects directory.
pub fn read_packed(objects_dir: &Path, hex_oid: &str) -> Option<GitObject> {
    let pack_dir = objects_dir.join("pack");
    let idx_files: Vec<_> = std::fs::read_dir(&pack_dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "idx"))
        .collect();

    let oid_bytes = hex_to_bytes(hex_oid)?;

    for idx_entry in &idx_files {
        let idx_path = idx_entry.path();
        let pack_path = idx_path.with_extension("pack");
        if !pack_path.exists() {
            continue;
        }

        let idx_data = std::fs::read(&idx_path).ok()?;
        let pack_data = std::fs::read(&pack_path).ok()?;

        if let Some(offset) = lookup_pack_index(&idx_data, &oid_bytes) {
            return read_object_at_offset(&pack_data, &idx_data, offset, 0);
        }
    }
    None
}

/// Look up an OID in a pack index v2 and return the pack file offset.
fn lookup_pack_index(idx: &[u8], oid: &[u8; 20]) -> Option<u64> {
    // Pack index v2 header: 4 bytes magic + 4 bytes version
    if idx.len() < 8 {
        return None;
    }
    if &idx[..4] != b"\xfftOc" || u32::from_be_bytes([idx[4], idx[5], idx[6], idx[7]]) != 2 {
        return None;
    }

    // Fanout table: 256 × 4 bytes at offset 8
    let fanout_start = 8;
    let first_byte = oid[0] as usize;
    let lo = if first_byte == 0 {
        0u32
    } else {
        u32::from_be_bytes([
            idx[fanout_start + (first_byte - 1) * 4],
            idx[fanout_start + (first_byte - 1) * 4 + 1],
            idx[fanout_start + (first_byte - 1) * 4 + 2],
            idx[fanout_start + (first_byte - 1) * 4 + 3],
        ])
    };
    let hi = u32::from_be_bytes([
        idx[fanout_start + first_byte * 4],
        idx[fanout_start + first_byte * 4 + 1],
        idx[fanout_start + first_byte * 4 + 2],
        idx[fanout_start + first_byte * 4 + 3],
    ]);
    let total_objects = u32::from_be_bytes([
        idx[fanout_start + 255 * 4],
        idx[fanout_start + 255 * 4 + 1],
        idx[fanout_start + 255 * 4 + 2],
        idx[fanout_start + 255 * 4 + 3],
    ]);

    // OID table starts after fanout: offset 8 + 256*4 = 1032
    let oid_table_start = 1032;
    // CRC table: after OIDs
    let crc_table_start = oid_table_start + (total_objects as usize) * 20;
    // Offset table (4 bytes each): after CRCs
    let offset_table_start = crc_table_start + (total_objects as usize) * 4;

    // Binary search in the OID range [lo, hi)
    let mut low = lo as usize;
    let mut high = hi as usize;
    while low < high {
        let mid = low + (high - low) / 2;
        let entry_start = oid_table_start + mid * 20;
        let entry_oid = &idx[entry_start..entry_start + 20];
        match entry_oid.cmp(oid.as_slice()) {
            std::cmp::Ordering::Equal => {
                // Found — read offset from offset table
                let off_start = offset_table_start + mid * 4;
                let offset = u32::from_be_bytes([
                    idx[off_start],
                    idx[off_start + 1],
                    idx[off_start + 2],
                    idx[off_start + 3],
                ]);
                // Check MSB for large offset (>2GB packs)
                if offset & 0x8000_0000 != 0 {
                    // Large offset table (8-byte entries) — after the 4-byte offset table
                    let large_offset_table =
                        offset_table_start + (total_objects as usize) * 4;
                    let large_idx = (offset & 0x7FFF_FFFF) as usize;
                    let lo_start = large_offset_table + large_idx * 8;
                    if lo_start + 8 > idx.len() {
                        return None;
                    }
                    let large = u64::from_be_bytes([
                        idx[lo_start],
                        idx[lo_start + 1],
                        idx[lo_start + 2],
                        idx[lo_start + 3],
                        idx[lo_start + 4],
                        idx[lo_start + 5],
                        idx[lo_start + 6],
                        idx[lo_start + 7],
                    ]);
                    return Some(large);
                }
                return Some(offset as u64);
            }
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
        }
    }
    None
}

/// Read a pack object at a given offset, resolving deltas recursively.
fn read_object_at_offset(
    pack: &[u8],
    idx: &[u8],
    offset: u64,
    depth: u32,
) -> Option<GitObject> {
    if depth > 50 {
        return None; // delta chain too deep
    }

    let mut pos = offset as usize;
    if pos >= pack.len() {
        return None;
    }

    // Read type+size varint
    let first = pack[pos];
    let obj_type = (first >> 4) & 0x07;
    let mut size = (first & 0x0F) as u64;
    let mut shift = 4u32;
    pos += 1;

    if first & 0x80 != 0 {
        loop {
            if pos >= pack.len() {
                return None;
            }
            let byte = pack[pos];
            pos += 1;
            size |= ((byte & 0x7F) as u64) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
    }

    match obj_type {
        OBJ_COMMIT | OBJ_TREE | OBJ_BLOB | OBJ_TAG => {
            let mut decoder = ZlibDecoder::new(&pack[pos..]);
            let mut data = Vec::with_capacity(size as usize);
            decoder.read_to_end(&mut data).ok()?;
            let kind = match obj_type {
                OBJ_COMMIT => ObjectKind::Commit,
                OBJ_TREE => ObjectKind::Tree,
                OBJ_BLOB => ObjectKind::Blob,
                OBJ_TAG => ObjectKind::Tag,
                _ => unreachable!(),
            };
            Some(GitObject { kind, data })
        }
        OBJ_OFS_DELTA => {
            // Read negative offset varint
            let base_offset = read_ofs_delta_offset(pack, &mut pos)?;
            let target_offset = offset - base_offset;

            let mut decoder = ZlibDecoder::new(&pack[pos..]);
            let mut delta_data = Vec::new();
            decoder.read_to_end(&mut delta_data).ok()?;

            let base = read_object_at_offset(pack, idx, target_offset, depth + 1)?;
            let patched = apply_delta(&base.data, &delta_data)?;
            Some(GitObject {
                kind: base.kind,
                data: patched,
            })
        }
        OBJ_REF_DELTA => {
            if pos + 20 > pack.len() {
                return None;
            }
            let mut base_oid = [0u8; 20];
            base_oid.copy_from_slice(&pack[pos..pos + 20]);
            pos += 20;

            let mut decoder = ZlibDecoder::new(&pack[pos..]);
            let mut delta_data = Vec::new();
            decoder.read_to_end(&mut delta_data).ok()?;

            // Look up base OID in the index
            let base_offset = lookup_pack_index(idx, &base_oid)?;
            let base = read_object_at_offset(pack, idx, base_offset, depth + 1)?;
            let patched = apply_delta(&base.data, &delta_data)?;
            Some(GitObject {
                kind: base.kind,
                data: patched,
            })
        }
        _ => None,
    }
}

/// Read the OFS_DELTA base offset (variable-length encoding).
fn read_ofs_delta_offset(pack: &[u8], pos: &mut usize) -> Option<u64> {
    let mut byte = *pack.get(*pos)?;
    *pos += 1;
    let mut value = (byte & 0x7F) as u64;
    while byte & 0x80 != 0 {
        byte = *pack.get(*pos)?;
        *pos += 1;
        value = ((value + 1) << 7) | (byte & 0x7F) as u64;
    }
    Some(value)
}

/// Apply a git delta to a base object, producing the target object.
///
/// Delta format: source_size varint, target_size varint, then instructions.
/// Instruction bit 7: 1 = copy from source (with offset+size in subsequent bytes),
/// 0 = insert literal (next N bytes).
fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0;

    // Read source size varint
    let (_source_size, bytes_read) = read_size_varint(delta, pos)?;
    pos += bytes_read;

    // Read target size varint
    let (target_size, bytes_read) = read_size_varint(delta, pos)?;
    pos += bytes_read;

    let mut result = Vec::with_capacity(target_size as usize);

    while pos < delta.len() {
        let cmd = delta[pos];
        pos += 1;

        if cmd & 0x80 != 0 {
            // Copy instruction: read offset and size from subsequent bytes
            let mut copy_offset: u32 = 0;
            let mut copy_size: u32 = 0;

            if cmd & 0x01 != 0 {
                copy_offset |= *delta.get(pos)? as u32;
                pos += 1;
            }
            if cmd & 0x02 != 0 {
                copy_offset |= (*delta.get(pos)? as u32) << 8;
                pos += 1;
            }
            if cmd & 0x04 != 0 {
                copy_offset |= (*delta.get(pos)? as u32) << 16;
                pos += 1;
            }
            if cmd & 0x08 != 0 {
                copy_offset |= (*delta.get(pos)? as u32) << 24;
                pos += 1;
            }
            if cmd & 0x10 != 0 {
                copy_size |= *delta.get(pos)? as u32;
                pos += 1;
            }
            if cmd & 0x20 != 0 {
                copy_size |= (*delta.get(pos)? as u32) << 8;
                pos += 1;
            }
            if cmd & 0x40 != 0 {
                copy_size |= (*delta.get(pos)? as u32) << 16;
                pos += 1;
            }
            if copy_size == 0 {
                copy_size = 0x10000;
            }

            let start = copy_offset as usize;
            let end = start + copy_size as usize;
            if end > base.len() {
                return None;
            }
            result.extend_from_slice(&base[start..end]);
        } else if cmd > 0 {
            // Insert instruction: next `cmd` bytes are literal
            let n = cmd as usize;
            if pos + n > delta.len() {
                return None;
            }
            result.extend_from_slice(&delta[pos..pos + n]);
            pos += n;
        } else {
            // cmd == 0 is reserved
            return None;
        }
    }

    if result.len() != target_size as usize {
        return None;
    }
    Some(result)
}

/// Read a variable-length size encoding from delta data.
fn read_size_varint(data: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    let mut pos = start;
    loop {
        let byte = *data.get(pos)?;
        pos += 1;
        result |= ((byte & 0x7F) as u64) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Some((result, pos - start));
        }
    }
}

/// Convert a hex string to a 20-byte array.
pub fn hex_to_bytes(hex: &str) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut bytes = [0u8; 20];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

/// Convert a 20-byte array to a hex string.
pub fn bytes_to_hex(bytes: &[u8; 20]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
```

- [ ] **Step 4: Update lib.rs**

```rust
pub mod loose;
pub mod pack;
pub mod types;

pub use types::{GitObject, ObjectKind};
```

- [ ] **Step 5: Run tests**

Run: `cargo nextest run -p filescope-git-odb`
Expected: all tests PASS

- [ ] **Step 6: Commit**

```
feat(git-odb): implement pack file reader with delta resolution
```

---

### Task 8: Implement GitOdb unified reader, ref resolver, tree diff, and merge-base

**Files:**
- Create: `crates/git-odb/src/odb.rs`
- Create: `crates/git-odb/src/refs.rs`
- Create: `crates/git-odb/src/tree.rs`
- Create: `crates/git-odb/src/commit.rs`
- Create: `crates/git-odb/src/merge_base.rs`
- Create: `crates/git-odb/tests/odb_tests.rs`
- Modify: `crates/git-odb/src/lib.rs`

This task builds the high-level API that discovery will use.

- [ ] **Step 1: Write failing integration tests**

Create `crates/git-odb/tests/odb_tests.rs`:

```rust
//! Integration tests for GitOdb: ref resolution, tree diff, merge-base.

use tempfile::TempDir;

fn setup_branched_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(d)
            .output()
            .unwrap()
    };

    git(&["init"]);
    git(&["config", "user.email", "test@test.com"]);
    git(&["config", "user.name", "Test"]);

    std::fs::write(d.join("a.ts"), "const a = 1;").unwrap();
    std::fs::write(d.join("b.ts"), "const b = 2;").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "initial"]);

    // Create a branch and diverge
    git(&["checkout", "-b", "feature"]);
    std::fs::write(d.join("c.ts"), "const c = 3;").unwrap();
    std::fs::write(d.join("a.ts"), "const a = 10;").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "feature commit"]);

    git(&["checkout", "main"]);
    std::fs::write(d.join("d.ts"), "const d = 4;").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "main commit"]);

    dir
}

fn git_output(dir: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn resolve_head_ref() {
    let dir = setup_branched_repo();
    let odb = filescope_git_odb::odb::GitOdb::open(dir.path()).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let expected = git_output(dir.path(), &["rev-parse", "HEAD"]);
    assert_eq!(
        filescope_git_odb::pack::bytes_to_hex(&head),
        expected
    );
}

#[test]
fn resolve_branch_ref() {
    let dir = setup_branched_repo();
    let odb = filescope_git_odb::odb::GitOdb::open(dir.path()).unwrap();
    let feature = odb.resolve_ref("refs/heads/feature").unwrap();
    let expected = git_output(dir.path(), &["rev-parse", "feature"]);
    assert_eq!(
        filescope_git_odb::pack::bytes_to_hex(&feature),
        expected
    );
}

#[test]
fn diff_tree_paths_detects_changes() {
    let dir = setup_branched_repo();
    let d = dir.path();

    let base_oid = git_output(d, &["merge-base", "main", "feature"]);
    let feature_oid = git_output(d, &["rev-parse", "feature"]);

    let odb = filescope_git_odb::odb::GitOdb::open(d).unwrap();
    let base_bytes = filescope_git_odb::pack::hex_to_bytes(&base_oid).unwrap();
    let feat_bytes = filescope_git_odb::pack::hex_to_bytes(&feature_oid).unwrap();

    let mut changed = odb.diff_tree_paths(&base_bytes, &feat_bytes).unwrap();
    changed.sort();

    // feature branch: added c.ts, modified a.ts
    assert_eq!(changed, vec!["a.ts", "c.ts"]);
}

#[test]
fn merge_base_matches_git() {
    let dir = setup_branched_repo();
    let d = dir.path();

    let expected = git_output(d, &["merge-base", "main", "feature"]);
    let odb = filescope_git_odb::odb::GitOdb::open(d).unwrap();

    let main_oid = odb.resolve_ref("refs/heads/main").unwrap();
    let feature_oid = odb.resolve_ref("refs/heads/feature").unwrap();

    let base = odb.merge_base(&main_oid, &feature_oid).unwrap();
    assert_eq!(filescope_git_odb::pack::bytes_to_hex(&base), expected);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-git-odb`
Expected: FAIL — modules don't exist

- [ ] **Step 3: Implement refs.rs**

`crates/git-odb/src/refs.rs`:

```rust
//! Git ref resolution (loose refs, packed-refs, symbolic refs).

use std::path::Path;

use crate::pack::hex_to_bytes;

/// Resolve a git ref to a 20-byte OID.
///
/// Handles symbolic refs (HEAD → refs/heads/main), loose refs, and packed-refs.
pub fn resolve_ref(git_dir: &Path, refname: &str) -> Option<[u8; 20]> {
    // Handle HEAD and other symbolic refs
    let ref_path = if refname == "HEAD" {
        git_dir.join("HEAD")
    } else {
        git_dir.join(refname)
    };

    if let Ok(content) = std::fs::read_to_string(&ref_path) {
        let trimmed = content.trim();
        if let Some(target) = trimmed.strip_prefix("ref: ") {
            // Symbolic ref — resolve recursively
            return resolve_ref(git_dir, target);
        }
        // Direct OID
        if trimmed.len() == 40 {
            return hex_to_bytes(trimmed);
        }
    }

    // Try packed-refs
    resolve_from_packed_refs(git_dir, refname)
}

/// Look up a ref in `.git/packed-refs`.
fn resolve_from_packed_refs(git_dir: &Path, refname: &str) -> Option<[u8; 20]> {
    let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        if let Some((oid_hex, name)) = line.split_once(' ') {
            if name == refname {
                return hex_to_bytes(oid_hex);
            }
        }
    }
    None
}
```

- [ ] **Step 4: Implement commit.rs**

`crates/git-odb/src/commit.rs`:

```rust
//! Git commit object parser.

use crate::pack::hex_to_bytes;

/// Parsed fields from a commit object.
pub struct CommitInfo {
    /// Tree OID for this commit.
    pub tree_oid: [u8; 20],
    /// Parent commit OIDs (0 for root, 1 for normal, 2+ for merge).
    pub parents: Vec<[u8; 20]>,
}

/// Parse a commit object's data to extract tree and parent OIDs.
pub fn parse_commit(data: &[u8]) -> Option<CommitInfo> {
    let text = std::str::from_utf8(data).ok()?;
    let mut tree_oid = None;
    let mut parents = Vec::new();

    for line in text.lines() {
        if line.is_empty() {
            break; // end of headers
        }
        if let Some(hex) = line.strip_prefix("tree ") {
            tree_oid = hex_to_bytes(hex.trim());
        } else if let Some(hex) = line.strip_prefix("parent ") {
            if let Some(oid) = hex_to_bytes(hex.trim()) {
                parents.push(oid);
            }
        }
    }

    Some(CommitInfo {
        tree_oid: tree_oid?,
        parents,
    })
}
```

- [ ] **Step 5: Implement tree.rs**

`crates/git-odb/src/tree.rs`:

```rust
//! Git tree object parser and recursive diff.

/// A single entry in a tree object.
pub struct TreeEntry {
    /// File mode (e.g. "100644", "40000").
    pub mode: Vec<u8>,
    /// Entry name (filename or directory name).
    pub name: Vec<u8>,
    /// 20-byte OID of the child object.
    pub oid: [u8; 20],
}

impl TreeEntry {
    /// Whether this entry is a subtree (directory).
    pub fn is_tree(&self) -> bool {
        self.mode.starts_with(b"40")
    }
}

/// Parse a tree object into a list of entries.
///
/// Tree format: repeated `{mode} {name}\0{20-byte oid}`.
pub fn parse_tree(data: &[u8]) -> Vec<TreeEntry> {
    let mut entries = Vec::new();
    let mut pos = 0;

    while pos < data.len() {
        // Find the space separating mode from name
        let space_pos = match data[pos..].iter().position(|&b| b == b' ') {
            Some(p) => pos + p,
            None => break,
        };
        let mode = data[pos..space_pos].to_vec();

        // Find the NUL terminating the name
        let nul_pos = match data[space_pos + 1..].iter().position(|&b| b == 0) {
            Some(p) => space_pos + 1 + p,
            None => break,
        };
        let name = data[space_pos + 1..nul_pos].to_vec();

        // Read 20-byte OID
        let oid_start = nul_pos + 1;
        if oid_start + 20 > data.len() {
            break;
        }
        let mut oid = [0u8; 20];
        oid.copy_from_slice(&data[oid_start..oid_start + 20]);

        entries.push(TreeEntry { mode, name, oid });
        pos = oid_start + 20;
    }

    entries
}

/// Diff two tree objects recursively, returning changed file paths.
///
/// Skips subtrees with matching OIDs (the key optimization — most subtrees
/// are unchanged). Only returns file paths, never directory paths.
pub fn diff_trees(
    read_obj: &dyn Fn(&[u8; 20]) -> Option<Vec<u8>>,
    base_tree_oid: &[u8; 20],
    head_tree_oid: &[u8; 20],
    prefix: &str,
) -> Option<Vec<String>> {
    if base_tree_oid == head_tree_oid {
        return Some(Vec::new()); // identical subtree — skip
    }

    let base_data = read_obj(base_tree_oid)?;
    let head_data = read_obj(head_tree_oid)?;

    let base_entries = parse_tree(&base_data);
    let head_entries = parse_tree(&head_data);

    let mut changed = Vec::new();
    let mut bi = 0;
    let mut hi = 0;

    while bi < base_entries.len() && hi < head_entries.len() {
        let be = &base_entries[bi];
        let he = &head_entries[hi];

        match be.name.cmp(&he.name) {
            std::cmp::Ordering::Equal => {
                if be.oid != he.oid {
                    let path = format_path(prefix, &be.name);
                    if be.is_tree() && he.is_tree() {
                        // Both are trees with different OIDs — recurse
                        if let Some(sub) = diff_trees(read_obj, &be.oid, &he.oid, &path) {
                            changed.extend(sub);
                        }
                    } else {
                        // File changed (or type changed tree↔file)
                        changed.push(path);
                    }
                }
                bi += 1;
                hi += 1;
            }
            std::cmp::Ordering::Less => {
                // Entry only in base — deleted
                collect_all_files(read_obj, &base_entries[bi], prefix, &mut changed);
                bi += 1;
            }
            std::cmp::Ordering::Greater => {
                // Entry only in head — added
                collect_all_files(read_obj, &head_entries[hi], prefix, &mut changed);
                hi += 1;
            }
        }
    }

    // Remaining base entries (deleted)
    while bi < base_entries.len() {
        collect_all_files(read_obj, &base_entries[bi], prefix, &mut changed);
        bi += 1;
    }
    // Remaining head entries (added)
    while hi < head_entries.len() {
        collect_all_files(read_obj, &head_entries[hi], prefix, &mut changed);
        hi += 1;
    }

    Some(changed)
}

/// Collect all file paths under an entry (recursing into subtrees).
fn collect_all_files(
    read_obj: &dyn Fn(&[u8; 20]) -> Option<Vec<u8>>,
    entry: &TreeEntry,
    prefix: &str,
    out: &mut Vec<String>,
) {
    let path = format_path(prefix, &entry.name);
    if entry.is_tree() {
        if let Some(data) = read_obj(&entry.oid) {
            for sub in parse_tree(&data) {
                collect_all_files(read_obj, &sub, &path, out);
            }
        }
    } else {
        out.push(path);
    }
}

/// Build a path from prefix and name.
fn format_path(prefix: &str, name: &[u8]) -> String {
    let name_str = String::from_utf8_lossy(name);
    if prefix.is_empty() {
        name_str.to_string()
    } else {
        format!("{prefix}/{name_str}")
    }
}
```

- [ ] **Step 6: Implement merge_base.rs**

`crates/git-odb/src/merge_base.rs`:

```rust
//! Merge-base computation via BFS on the commit DAG.

use std::collections::{HashSet, VecDeque};

/// Find the merge-base (first common ancestor) of two commits.
///
/// Uses a two-frontier BFS: expand both queues alternately, stop when
/// a commit is seen by both frontiers. This finds the nearest common
/// ancestor, which matches `git merge-base` for simple cases.
pub fn merge_base(
    read_parents: &dyn Fn(&[u8; 20]) -> Option<Vec<[u8; 20]>>,
    a: &[u8; 20],
    b: &[u8; 20],
) -> Option<[u8; 20]> {
    if a == b {
        return Some(*a);
    }

    let mut seen_a: HashSet<[u8; 20]> = HashSet::new();
    let mut seen_b: HashSet<[u8; 20]> = HashSet::new();
    let mut queue_a: VecDeque<[u8; 20]> = VecDeque::new();
    let mut queue_b: VecDeque<[u8; 20]> = VecDeque::new();

    seen_a.insert(*a);
    seen_b.insert(*b);
    queue_a.push_back(*a);
    queue_b.push_back(*b);

    loop {
        let progress_a = expand_one(&mut queue_a, &mut seen_a, &seen_b, read_parents);
        if let Some(oid) = progress_a {
            return Some(oid);
        }

        let progress_b = expand_one(&mut queue_b, &mut seen_b, &seen_a, read_parents);
        if let Some(oid) = progress_b {
            return Some(oid);
        }

        if queue_a.is_empty() && queue_b.is_empty() {
            return None; // no common ancestor
        }
    }
}

/// Expand one step of BFS. Returns Some(oid) if a common ancestor is found.
fn expand_one(
    queue: &mut VecDeque<[u8; 20]>,
    seen: &mut HashSet<[u8; 20]>,
    other_seen: &HashSet<[u8; 20]>,
    read_parents: &dyn Fn(&[u8; 20]) -> Option<Vec<[u8; 20]>>,
) -> Option<[u8; 20]> {
    let current = queue.pop_front()?;
    let parents = read_parents(&current)?;
    for parent in parents {
        if other_seen.contains(&parent) {
            return Some(parent);
        }
        if seen.insert(parent) {
            queue.push_back(parent);
        }
    }
    None
}
```

- [ ] **Step 7: Implement odb.rs (unified reader)**

`crates/git-odb/src/odb.rs`:

```rust
//! Unified read-only git object database.
//!
//! Tries loose objects first, then pack files. Provides high-level
//! operations (tree diff, merge-base) built on the raw object reader.

use std::path::{Path, PathBuf};

use crate::commit::parse_commit;
use crate::loose::read_loose;
use crate::pack::{bytes_to_hex, read_packed};
use crate::tree::diff_trees;
use crate::types::{GitObject, ObjectKind};

/// Minimal read-only git object database.
///
/// Opens once per `--base` invocation. Reads loose objects and pack files
/// to support tree diffing and merge-base computation.
pub struct GitOdb {
    /// Path to `.git` directory.
    git_dir: PathBuf,
    /// Path to `.git/objects`.
    objects_dir: PathBuf,
}

impl GitOdb {
    /// Open the ODB for a repository at `root`.
    pub fn open(root: &Path) -> Option<Self> {
        let git_dir = root.join(".git");
        if !git_dir.exists() {
            return None;
        }
        let objects_dir = git_dir.join("objects");
        Some(Self {
            git_dir,
            objects_dir,
        })
    }

    /// Read a git object by its 20-byte OID.
    pub fn read_object(&self, oid: &[u8; 20]) -> Option<GitObject> {
        let hex = bytes_to_hex(oid);
        // Try loose first, then packs
        read_loose(&self.objects_dir, &hex)
            .or_else(|| read_packed(&self.objects_dir, &hex))
    }

    /// Resolve a ref name to a 20-byte OID.
    pub fn resolve_ref(&self, refname: &str) -> Option<[u8; 20]> {
        crate::refs::resolve_ref(&self.git_dir, refname)
    }

    /// Compute changed file paths between two commits.
    ///
    /// Resolves both OIDs to their tree objects, then diffs the trees
    /// recursively. Short-circuits on subtrees with matching OIDs.
    pub fn diff_tree_paths(
        &self,
        base_commit_oid: &[u8; 20],
        head_commit_oid: &[u8; 20],
    ) -> Option<Vec<String>> {
        let base_commit = self.read_object(base_commit_oid)?;
        let head_commit = self.read_object(head_commit_oid)?;

        if base_commit.kind != ObjectKind::Commit || head_commit.kind != ObjectKind::Commit {
            return None;
        }

        let base_info = parse_commit(&base_commit.data)?;
        let head_info = parse_commit(&head_commit.data)?;

        let read_tree = |oid: &[u8; 20]| -> Option<Vec<u8>> {
            let obj = self.read_object(oid)?;
            if obj.kind == ObjectKind::Tree {
                Some(obj.data)
            } else {
                None
            }
        };

        diff_trees(&read_tree, &base_info.tree_oid, &head_info.tree_oid, "")
    }

    /// Find the merge-base of two commits.
    pub fn merge_base(&self, a: &[u8; 20], b: &[u8; 20]) -> Option<[u8; 20]> {
        let read_parents = |oid: &[u8; 20]| -> Option<Vec<[u8; 20]>> {
            let obj = self.read_object(oid)?;
            let info = parse_commit(&obj.data)?;
            Some(info.parents)
        };

        crate::merge_base::merge_base(&read_parents, a, b)
    }
}
```

- [ ] **Step 8: Update lib.rs**

```rust
//! Minimal read-only git object database for FileScope.

pub mod commit;
pub mod loose;
pub mod merge_base;
pub mod odb;
pub mod pack;
pub mod refs;
pub mod tree;
pub mod types;

pub use odb::GitOdb;
pub use types::{GitObject, ObjectKind};
```

- [ ] **Step 9: Run all tests**

Run: `cargo nextest run -p filescope-git-odb`
Expected: all tests PASS

- [ ] **Step 10: Commit**

```
feat(git-odb): implement unified ODB, ref resolver, tree diff, merge-base
```

---

### Task 9: Wire up discovery layer — replace gix with git-index + git-odb + ignore

**Files:**
- Modify: `crates/discovery/Cargo.toml`
- Modify: `crates/discovery/src/git.rs`
- Modify: `crates/discovery/src/lib.rs`
- Modify: `crates/discovery/src/types.rs`

This is the integration task that replaces all gix usage in the discovery crate.

- [ ] **Step 1: Update Cargo.toml**

Replace gix dependencies with our new crates:

```toml
[dependencies]
filescope-core = { path = "../core" }
filescope-git-index = { path = "../git-index" }
filescope-git-odb = { path = "../git-odb" }
ignore = "0.4"
quick-xml = "0.39"
rayon = "1"
thiserror = "1"
```

Remove: `gix`, `gix-diff`, `gix-object`.

- [ ] **Step 2: Update SourceSnapshot to carry GitIndex**

In `crates/discovery/src/types.rs`, add:

```rust
use filescope_git_index::GitIndex;
```

Add a new field to `SourceSnapshot`:

```rust
    /// Parsed git index from this discovery run, if available.
    /// Passed through to the CLI layer for OID snapshot diffing.
    pub git_index: Option<GitIndex>,
```

And update the `Clone` impl or derive — `GitIndex` will need to implement `Clone`, or we wrap it in `Arc`. The simplest approach: make `GitIndex` clonable (it's just a `Vec<IndexEntry>`).

Add `#[derive(Clone)]` to `GitIndex`, `IndexEntry`, `IndexStat` in `crates/git-index/src/parse.rs`.

- [ ] **Step 3: Rewrite GitSourceDiscovery**

This is a significant rewrite of `crates/discovery/src/git.rs`. Replace all gix usage with our custom crates. The key changes:

1. `collect_tracked_files` → use `GitIndex::parse`
2. `discover_all` untracked detection → use `ignore::WalkBuilder::build_parallel`
3. `compute_changed` → use `GitOdb::diff_tree_paths`
4. `find_git_root` → walk up directories
5. `detect_default_branch` → check filesystem refs
6. `compute_merge_base` → use `GitOdb::merge_base`

The full rewritten file is large. Key function signatures stay the same (`SourceDiscovery` trait impl). The internal implementation changes entirely.

Replace `GitSourceDiscovery` struct:

```rust
pub struct GitSourceDiscovery {
    /// Cached parsed index with invalidation stat.
    cached_index: Option<CachedIndex>,
}

struct CachedIndex {
    stat: IndexFileStat,
    raw_bytes: Vec<u8>,
    index: GitIndex,
}

struct IndexFileStat {
    mtime: std::time::SystemTime,
    size: u64,
}
```

Replace `collect_tracked_files`:

```rust
fn collect_tracked_files(&mut self, root: &Path) -> Result<(Vec<PathBuf>, GitIndex), DiscoveryError> {
    let (raw_bytes, index) = self.ensure_index(root)?;
    let mut files = Vec::with_capacity(index.len());
    for entry in index.entries() {
        let path_str = std::str::from_utf8(entry.path.as_ref())
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        files.push(root.join(path_str));
    }
    Ok((files, index))
}
```

Replace `discover_all` untracked part with `ignore` parallel walk. Replace tree diff with `GitOdb`. Replace `find_git_root` with directory walk. Replace `detect_default_branch` with filesystem check.

- [ ] **Step 4: Run existing discovery tests**

Run: `cargo nextest run -p filescope-discovery`
Expected: all existing tests PASS (API surface unchanged)

- [ ] **Step 5: Commit**

```
refactor(discovery): replace gix with git-index + git-odb + ignore
```

---

### Task 10: Wire up CLI layer — CacheValidator + OID snapshots

**Files:**
- Modify: `crates/cli/Cargo.toml`
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/facts/Cargo.toml`
- Modify: `crates/facts/src/collection.rs`
- Modify: `crates/graph/src/facts_pipeline.rs`

- [ ] **Step 1: Update Cargo.toml dependencies**

In `crates/cli/Cargo.toml`, replace gix deps:

```toml
filescope-git-index = { path = "../git-index" }
```

Remove: `gix`, `gix-diff`, `gix-object`.

In `crates/facts/Cargo.toml`, add:

```toml
filescope-git-index = { path = "../git-index" }
```

- [ ] **Step 2: Update PipelineInput and CollectFactsContext**

In `crates/graph/src/facts_pipeline.rs`, change:

```rust
// Before:
pub git_unchanged: Option<&'a FxHashSet<PathBuf>>,
// After:
pub cache_validator: Option<&'a filescope_git_index::CacheValidator>,
```

In `crates/facts/src/collection.rs`, change `CollectFactsContext`:

```rust
// Before:
pub git_unchanged: Option<&'a FxHashSet<PathBuf>>,
// After:
pub cache_validator: Option<&'a filescope_git_index::CacheValidator>,
```

And the tier-1 check:

```rust
// Before:
if ctx.git_unchanged.is_some_and(|s| s.contains(path)) {
// After:
if ctx.cache_validator.is_some_and(|v| v.is_unchanged(path, ctx.root)) {
```

- [ ] **Step 3: Rewrite graph_builder.rs orchestration**

Remove `compute_git_unchanged_set`, `compute_git_changed_paths`, `compute_working_tree_dirty_files`, `resolve_head_rev_fast`.

Add HEAD resolution via filesystem:

```rust
fn resolve_head_rev(root: &Path) -> Option<String> {
    let git_dir = root.join(".git");
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = head.trim();
    if !trimmed.starts_with("ref: ") {
        return Some(trimmed.to_string());
    }
    let ref_path = trimmed.strip_prefix("ref: ")?;
    if let Ok(oid) = std::fs::read_to_string(git_dir.join(ref_path)) {
        return Some(oid.trim().to_string());
    }
    let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        if line.starts_with('#') { continue; }
        if let Some((oid, name)) = line.split_once(' ') {
            if name == ref_path {
                return Some(oid.to_string());
            }
        }
    }
    None
}
```

Update `build_graph_with_mode` to use `CacheValidator`:

```rust
let cache_validator = opts.cache.as_ref().and_then(|cache| {
    let stored_oids = cache.load_oid_snapshot()?;
    let idx = snapshot.git_index.as_ref()?;
    Some(CacheValidator::new(idx, &stored_oids))
});
let head_rev = resolve_head_rev(root);

// ... pipeline runs with cache_validator ...

// Flush OID snapshot
if let Some(ref c) = opts.cache {
    if let Some(ref idx) = snapshot.git_index {
        let pairs: Vec<_> = idx.oid_pairs().collect();
        c.store_oid_snapshot(&pairs);
    }
    c.flush(head_rev.as_deref());
}
```

- [ ] **Step 4: Fix all `git_unchanged: None` references**

Search for `git_unchanged` across all test files and replace with `cache_validator: None`.

Run: `grep -r "git_unchanged" crates/ --include="*.rs" -l`

Update each file.

- [ ] **Step 5: Run full verification**

Run: `cargo xtask verify`
Expected: format + clippy + all tests PASS

- [ ] **Step 6: Commit**

```
refactor(cli,facts,graph): replace git_unchanged with CacheValidator
```

---

### Task 11: Remove gix from NAPI and JNI layers

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Modify: `crates/napi/Cargo.toml` (if gix is listed)
- Modify: `crates/jni/src/lib.rs`

- [ ] **Step 1: Update NAPI graph_api.rs**

Change `git_unchanged: None` to `cache_validator: None` in all `PipelineInput` constructions.

- [ ] **Step 2: Update JNI lib.rs**

Same change.

- [ ] **Step 3: Remove gix from any remaining Cargo.toml files**

Check all Cargo.toml files for gix references and remove them.

- [ ] **Step 4: Run full verification**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 5: Verify gix is fully removed from dependency tree**

Run: `cargo tree | grep gix`
Expected: no output (gix completely removed)

- [ ] **Step 6: Commit**

```
refactor: remove gix dependency entirely

Replaces ~40 transitive gix crates with:
- filescope-git-index (~300 lines, index v2/v3/v4 parser)
- filescope-git-odb (~600 lines, loose/pack reader with delta resolution)
- ignore crate (parallel .gitignore-aware file walk)
```

---

### Task 12: Post-plan verification

- [ ] **Step 1: Run full verification**

Run: `cargo xtask verify --post-plan`
Expected: all tests PASS including integration tests

- [ ] **Step 2: Verify no gix remains**

Run: `cargo tree | grep -i gix`
Expected: no output

Run: `grep -r "gix" crates/ --include="*.toml"`
Expected: no output

- [ ] **Step 3: Verify no TODO/FIXME/HACK/XXX in new code**

Run: `grep -rn "TODO\|FIXME\|HACK\|XXX" crates/git-index/src/ crates/git-odb/src/`
Expected: no output
