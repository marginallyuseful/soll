//! Integration tests for `soll_git_index`.
//!
//! Test organisation:
//! - v2 parsing (single entry, multiple entries, long path, error cases)
//! - v4 parsing (prefix-compressed paths, no common prefix)
//! - Real-repo round-trip against this repository's own `.git/index`

use soll_git_index::GitIndex;

// ── v2 helpers ────────────────────────────────────────────────────────────────

/// Build a valid v2 index binary from a list of `(path, oid_byte, mtime_sec, size)` tuples.
///
/// Every OID byte is replicated across all 20 bytes; this keeps the helper
/// simple while still producing structurally correct entries.
fn build_v2_index(entries: &[(&str, u8, u32, u32)]) -> Vec<u8> {
    let mut buf = Vec::new();

    // Header: magic + version + count
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_be_bytes());

    for (path, oid_byte, mtime_sec, size) in entries {
        let entry_start = buf.len();

        // Stat block (40 bytes)
        buf.extend_from_slice(&0u32.to_be_bytes()); // ctime_sec
        buf.extend_from_slice(&0u32.to_be_bytes()); // ctime_nsec
        buf.extend_from_slice(&mtime_sec.to_be_bytes()); // mtime_sec
        buf.extend_from_slice(&0u32.to_be_bytes()); // mtime_nsec
        buf.extend_from_slice(&0u32.to_be_bytes()); // dev
        buf.extend_from_slice(&0u32.to_be_bytes()); // ino
        buf.extend_from_slice(&0o100644u32.to_be_bytes()); // mode
        buf.extend_from_slice(&0u32.to_be_bytes()); // uid
        buf.extend_from_slice(&0u32.to_be_bytes()); // gid
        buf.extend_from_slice(&size.to_be_bytes()); // size

        // OID (20 bytes)
        buf.extend_from_slice(&[*oid_byte; 20]);

        // Flags: name length in low 12 bits
        let name_len = path.len().min(0xFFF) as u16;
        buf.extend_from_slice(&name_len.to_be_bytes());

        // Path + NUL
        buf.extend_from_slice(path.as_bytes());
        buf.push(0u8);

        // Padding to 8-byte boundary from entry_start
        let consumed = buf.len() - entry_start;
        let rem = consumed % 8;
        if rem != 0 {
            buf.extend(std::iter::repeat_n(0u8, 8 - rem));
        }
    }

    // Trailing 20-byte checksum placeholder (all zeros is fine for these tests)
    buf.extend_from_slice(&[0u8; 20]);

    buf
}

// ── v4 helpers ────────────────────────────────────────────────────────────────

/// Encode a varint as used by the Git v4 index format.
fn encode_varint(mut n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.push((n & 0x7F) as u8);
    n >>= 7;
    while n > 0 {
        bytes.push(0x80 | ((n & 0x7F) as u8));
        n >>= 7;
    }
    bytes.reverse();
    bytes
}

/// Build a valid v4 index binary from `(path, oid_byte, mtime_sec, size)` tuples.
///
/// Paths are prefix-compressed relative to their immediate predecessor.
fn build_v4_index(entries: &[(&str, u8, u32, u32)]) -> Vec<u8> {
    let mut buf = Vec::new();

    // Header
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&4u32.to_be_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_be_bytes());

    let mut prev_path: &[u8] = b"";

    for (path, oid_byte, mtime_sec, size) in entries {
        let path_bytes = path.as_bytes();

        // Stat block (40 bytes)
        buf.extend_from_slice(&0u32.to_be_bytes()); // ctime_sec
        buf.extend_from_slice(&0u32.to_be_bytes()); // ctime_nsec
        buf.extend_from_slice(&mtime_sec.to_be_bytes()); // mtime_sec
        buf.extend_from_slice(&0u32.to_be_bytes()); // mtime_nsec
        buf.extend_from_slice(&0u32.to_be_bytes()); // dev
        buf.extend_from_slice(&0u32.to_be_bytes()); // ino
        buf.extend_from_slice(&0o100644u32.to_be_bytes()); // mode
        buf.extend_from_slice(&0u32.to_be_bytes()); // uid
        buf.extend_from_slice(&0u32.to_be_bytes()); // gid
        buf.extend_from_slice(&size.to_be_bytes()); // size

        // OID (20 bytes)
        buf.extend_from_slice(&[*oid_byte; 20]);

        // Flags (name_len capped at 0xFFF, no extended flag)
        let name_len = path_bytes.len().min(0xFFF) as u16;
        buf.extend_from_slice(&name_len.to_be_bytes());

        // Compute common prefix length with prev_path
        let common = prev_path
            .iter()
            .zip(path_bytes.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let strip_len = prev_path.len() - common;

        // Varint strip_len + NUL-terminated suffix
        buf.extend_from_slice(&encode_varint(strip_len));
        buf.extend_from_slice(&path_bytes[common..]);
        buf.push(0u8);

        prev_path = path_bytes;
    }

    // Trailing checksum placeholder
    buf.extend_from_slice(&[0u8; 20]);

    buf
}

// ── v2 tests ──────────────────────────────────────────────────────────────────

#[test]
fn parse_v2_single_entry() {
    let data = build_v2_index(&[("src/main.rs", 0xAB, 1_700_000_000, 512)]);
    let index = GitIndex::parse(&data).expect("should parse");

    assert_eq!(index.len(), 1);
    let entry = &index.entries()[0];
    assert_eq!(entry.path.as_ref() as &[u8], b"src/main.rs");
    assert_eq!(entry.oid, [0xAB; 20]);
    assert_eq!(entry.stat.mtime_sec, 1_700_000_000);
    assert_eq!(entry.stat.mtime_nsec, 0);
    assert_eq!(entry.stat.size, 512);
}

#[test]
fn parse_v2_multiple_entries() {
    let data = build_v2_index(&[
        ("src/lib.rs", 0x01, 1_000_000, 100),
        ("src/main.rs", 0x02, 2_000_000, 200),
        ("tests/integration.rs", 0x03, 3_000_000, 300),
    ]);
    let index = GitIndex::parse(&data).expect("should parse");

    assert_eq!(index.len(), 3);
    assert_eq!(index.entries()[0].path.as_ref() as &[u8], b"src/lib.rs");
    assert_eq!(index.entries()[1].path.as_ref() as &[u8], b"src/main.rs");
    assert_eq!(
        index.entries()[2].path.as_ref() as &[u8],
        b"tests/integration.rs"
    );
}

#[test]
fn parse_rejects_bad_magic() {
    let mut data = build_v2_index(&[("a.rs", 0x00, 0, 0)]);
    // Overwrite the magic bytes
    data[0] = b'X';
    assert!(GitIndex::parse(&data).is_none());
}

#[test]
fn parse_rejects_truncated_header() {
    // Only 8 bytes — not enough for the full 12-byte header
    let data = b"DIRC\x00\x00\x00\x02";
    assert!(GitIndex::parse(data).is_none());
}

#[test]
fn parse_rejects_truncated_entry() {
    let mut data = build_v2_index(&[("src/lib.rs", 0x01, 0, 0)]);
    // Chop the data in half to simulate a truncated entry
    let half = data.len() / 2;
    data.truncate(half);
    assert!(GitIndex::parse(&data).is_none());
}

#[test]
fn parse_v2_long_path() {
    // Construct a path that is longer than 0xFFF (4095) bytes.
    let long_path: String = "a/".repeat(2048); // 4096 chars
    let path_str = long_path.trim_end_matches('/');
    let data = build_v2_index(&[(path_str, 0xCC, 999, 42)]);
    let index = GitIndex::parse(&data).expect("should parse long path via NUL-scan");

    assert_eq!(index.len(), 1);
    assert_eq!(
        index.entries()[0].path.as_ref() as &[u8],
        path_str.as_bytes()
    );
}

// ── v4 tests ──────────────────────────────────────────────────────────────────

#[test]
fn parse_v4_prefix_compressed() {
    // All three entries share the "src/" prefix.
    let data = build_v4_index(&[
        ("src/lib.rs", 0x10, 1_000, 100),
        ("src/main.rs", 0x20, 2_000, 200),
        ("src/util.rs", 0x30, 3_000, 300),
    ]);
    let index = GitIndex::parse(&data).expect("should parse v4");

    assert_eq!(index.len(), 3);
    assert_eq!(index.entries()[0].path.as_ref() as &[u8], b"src/lib.rs");
    assert_eq!(index.entries()[1].path.as_ref() as &[u8], b"src/main.rs");
    assert_eq!(index.entries()[2].path.as_ref() as &[u8], b"src/util.rs");
}

#[test]
fn parse_v4_no_common_prefix() {
    // Entries with no shared prefix — strip_len equals the full previous path.
    let data = build_v4_index(&[("alpha.rs", 0xAA, 1_000, 50), ("beta.rs", 0xBB, 2_000, 60)]);
    let index = GitIndex::parse(&data).expect("should parse v4 no-prefix");

    assert_eq!(index.len(), 2);
    assert_eq!(index.entries()[0].path.as_ref() as &[u8], b"alpha.rs");
    assert_eq!(index.entries()[1].path.as_ref() as &[u8], b"beta.rs");
}

// ── Real-repo round-trip ──────────────────────────────────────────────────────

/// Resolve the path to the `index` file for a given repo root.
///
/// Handles both regular repos (`.git/index`) and worktrees, where `.git` is a
/// file whose content is `gitdir: <path>`.
fn resolve_index_path(repo_root: &std::path::Path) -> std::path::PathBuf {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return dot_git.join("index");
    }
    // Worktree: `.git` is a file containing "gitdir: <abs-path>"
    let content = std::fs::read_to_string(&dot_git)
        .unwrap_or_else(|e| panic!("could not read {}: {}", dot_git.display(), e));
    let gitdir = content
        .strip_prefix("gitdir: ")
        .expect("unexpected .git file format")
        .trim();
    std::path::Path::new(gitdir).join("index")
}

#[test]
fn parse_real_repo_index() {
    // Locate the repository root (this test lives in crates/git-index/tests/).
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .expect("could not resolve repo root");

    let index_path = resolve_index_path(repo_root);
    let data = std::fs::read(&index_path)
        .unwrap_or_else(|e| panic!("could not read {}: {}", index_path.display(), e));

    let git_index = GitIndex::parse(&data)
        .unwrap_or_else(|| panic!("failed to parse {}", index_path.display()));

    // Cross-check against `git ls-files`.
    let output = std::process::Command::new("git")
        .arg("ls-files")
        .current_dir(repo_root)
        .output()
        .expect("git ls-files failed");
    assert!(output.status.success(), "git ls-files returned non-zero");

    let ls_count = std::str::from_utf8(&output.stdout)
        .expect("utf8")
        .lines()
        .count();

    assert_eq!(
        git_index.len(),
        ls_count,
        "git index entry count ({}) differs from `git ls-files` count ({})",
        git_index.len(),
        ls_count
    );
}

#[test]
fn cache_tree_root_equals_the_head_tree_after_a_commit() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@t"]);
    git(&["config", "user.name", "t"]);
    git(&["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.ts"), "one").unwrap();
    std::fs::write(root.join("b.ts"), "two").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    std::fs::write(root.join("src/a.ts"), "three").unwrap();
    git(&["commit", "-q", "-a", "-m", "edit"]);

    let tree_hex = git(&["rev-parse", "HEAD^{tree}"]);
    let index = GitIndex::parse(&std::fs::read(root.join(".git/index")).unwrap()).unwrap();
    let root_oid = index.cache_tree_root().expect("cache tree present");
    let hex: String = root_oid.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, tree_hex.trim());

    std::fs::write(root.join("c.ts"), "new").unwrap();
    git(&["add", "c.ts"]);
    let index = GitIndex::parse(&std::fs::read(root.join(".git/index")).unwrap()).unwrap();
    assert_ne!(
        index.cache_tree_root().map(|o| o.to_vec()),
        Some(root_oid.to_vec())
    );
}
