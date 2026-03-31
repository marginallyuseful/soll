/// Tests for the VFS trait, OsFs, and MemoryFs implementations.
///
/// Covers:
/// - VFS-001: Vfs trait definition and OsFs implementation
/// - VFS-002: MemoryFs implementation (HashMap-backed in-memory filesystem)
use std::io;
use std::path::{Path, PathBuf};

use filescope_core::vfs::{MemoryFs, OsFs, Vfs};

// ============================================================
// VFS-001: Vfs trait + OsFs
// ============================================================

#[test]
fn osfs_read_to_string_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hello.txt");
    std::fs::write(&path, "hello world").unwrap();

    let fs = OsFs;
    let content = fs.read_to_string(&path).unwrap();
    assert_eq!(content, "hello world");
}

#[test]
fn osfs_read_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.bin");
    std::fs::write(&path, b"binary data").unwrap();

    let fs = OsFs;
    let data = fs.read(&path).unwrap();
    assert_eq!(data, b"binary data");
}

#[test]
fn osfs_read_to_string_missing_file() {
    let fs = OsFs;
    let result = fs.read_to_string(Path::new("/nonexistent/file.txt"));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn osfs_is_file_true() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("exists.ts");
    std::fs::write(&path, "").unwrap();

    let fs = OsFs;
    assert!(fs.is_file(&path));
}

#[test]
fn osfs_is_file_false_for_missing() {
    let fs = OsFs;
    assert!(!fs.is_file(Path::new("/nonexistent/file.ts")));
}

#[test]
fn osfs_is_file_false_for_directory() {
    let dir = tempfile::tempdir().unwrap();
    let fs = OsFs;
    assert!(!fs.is_file(dir.path()));
}

#[test]
fn osfs_is_dir_true() {
    let dir = tempfile::tempdir().unwrap();
    let fs = OsFs;
    assert!(fs.is_dir(dir.path()));
}

#[test]
fn osfs_is_dir_false_for_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.ts");
    std::fs::write(&path, "").unwrap();

    let fs = OsFs;
    assert!(!fs.is_dir(&path));
}

#[test]
fn osfs_is_dir_false_for_missing() {
    let fs = OsFs;
    assert!(!fs.is_dir(Path::new("/nonexistent/dir")));
}

#[test]
fn osfs_read_dir_lists_children() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.ts"), "").unwrap();
    std::fs::write(dir.path().join("b.ts"), "").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();

    let fs = OsFs;
    let mut entries = fs.read_dir(dir.path()).unwrap();
    entries.sort();

    assert_eq!(entries.len(), 3);
    assert!(entries.contains(&dir.path().join("a.ts")));
    assert!(entries.contains(&dir.path().join("b.ts")));
    assert!(entries.contains(&dir.path().join("sub")));
}

#[test]
fn osfs_read_dir_missing_returns_error() {
    let fs = OsFs;
    let result = fs.read_dir(Path::new("/nonexistent/dir"));
    assert!(result.is_err());
}

// ============================================================
// VFS-002: MemoryFs
// ============================================================

#[test]
fn memoryfs_read_to_string_existing() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/index.ts", "export const x = 1;");

    let content = fs.read_to_string(Path::new("src/index.ts")).unwrap();
    assert_eq!(content, "export const x = 1;");
}

#[test]
fn memoryfs_read_existing() {
    let mut fs = MemoryFs::new();
    fs.add_file("data.bin", "binary content");

    let data = fs.read(Path::new("data.bin")).unwrap();
    assert_eq!(data, b"binary content");
}

#[test]
fn memoryfs_read_to_string_missing() {
    let fs = MemoryFs::new();
    let result = fs.read_to_string(Path::new("nonexistent.ts"));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn memoryfs_is_file_true() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "");

    assert!(fs.is_file(Path::new("src/utils.ts")));
}

#[test]
fn memoryfs_is_file_false_for_missing() {
    let fs = MemoryFs::new();
    assert!(!fs.is_file(Path::new("nonexistent.ts")));
}

#[test]
fn memoryfs_is_file_false_for_directory() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/index.ts", "");

    // "src" is a directory (parent of a file), not a file itself.
    assert!(!fs.is_file(Path::new("src")));
}

#[test]
fn memoryfs_is_dir_true_for_parent() {
    let mut fs = MemoryFs::new();
    fs.add_file("packages/core/src/index.ts", "");

    assert!(fs.is_dir(Path::new("packages/core/src")));
    assert!(fs.is_dir(Path::new("packages/core")));
    assert!(fs.is_dir(Path::new("packages")));
}

#[test]
fn memoryfs_is_dir_false_for_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/index.ts", "");

    assert!(!fs.is_dir(Path::new("src/index.ts")));
}

#[test]
fn memoryfs_is_dir_false_for_missing() {
    let fs = MemoryFs::new();
    assert!(!fs.is_dir(Path::new("nonexistent")));
}

#[test]
fn memoryfs_add_dir_makes_is_dir_true() {
    let mut fs = MemoryFs::new();
    fs.add_dir("packages/server");

    assert!(fs.is_dir(Path::new("packages/server")));
    assert!(fs.is_dir(Path::new("packages")));
}

#[test]
fn memoryfs_read_dir_lists_files_and_subdirs() {
    let mut fs = MemoryFs::new();
    fs.add_file("root/a.ts", "");
    fs.add_file("root/b.ts", "");
    fs.add_file("root/sub/c.ts", "");

    let mut entries = fs.read_dir(Path::new("root")).unwrap();
    entries.sort();

    assert_eq!(entries.len(), 3);
    assert!(entries.contains(&PathBuf::from("root/a.ts")));
    assert!(entries.contains(&PathBuf::from("root/b.ts")));
    assert!(entries.contains(&PathBuf::from("root/sub")));
}

#[test]
fn memoryfs_read_dir_missing_returns_error() {
    let fs = MemoryFs::new();
    let result = fs.read_dir(Path::new("nonexistent"));
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn memoryfs_read_dir_empty_dir() {
    let mut fs = MemoryFs::new();
    fs.add_dir("empty");

    let entries = fs.read_dir(Path::new("empty")).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn memoryfs_trait_object_safe() {
    // Verify that Vfs can be used as a trait object.
    let mut fs = MemoryFs::new();
    fs.add_file("test.ts", "content");

    let vfs: &dyn Vfs = &fs;
    assert!(vfs.is_file(Path::new("test.ts")));
    assert_eq!(vfs.read_to_string(Path::new("test.ts")).unwrap(), "content");
}
