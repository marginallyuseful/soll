//! Trace store: the traced inputs of each test file with a content hash.
//!
//! The store keeps one postcard file for each test in `<git-common-dir>/soll/traces/`.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use soll_git_odb::GitOdb;
use xxhash_rust::xxh3::xxh3_64;

/// Schema version of the trace store format.
///
/// Bump this whenever the serialized layout changes in a backwards-incompatible
/// way. A reader treats an entry with another version as a missing entry.
pub const TRACE_STORE_SCHEMA_VERSION: u32 = 1;

/// How a traced run used an input path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum InputKind {
    /// The module loader loaded the file.
    Module,
    /// The process read the file contents.
    Read,
    /// The process listed the directory.
    Readdir,
}

/// One repository input of a traced run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceInput {
    /// The repository path of the input, with forward slashes.
    pub path: String,
    /// The ways that the run used the path, sorted and unique.
    pub kinds: Vec<InputKind>,
    /// The content hash of the file, or the hash of the sorted directory
    /// listing, at the time of the run.
    pub hash: [u8; 8],
}

/// The stored trace of one test file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEntry {
    /// Schema version, equal to [`TRACE_STORE_SCHEMA_VERSION`] for a usable entry.
    pub schema_version: u32,
    /// The repository path of the test file.
    pub test: String,
    /// The inputs of the run, sorted by path.
    pub inputs: Vec<TraceInput>,
}

impl TraceEntry {
    /// Creates an entry with the current schema version.
    pub fn new(test: String, inputs: Vec<TraceInput>) -> Self {
        Self {
            schema_version: TRACE_STORE_SCHEMA_VERSION,
            test,
            inputs,
        }
    }
}

fn traces_dir(root: &Path) -> PathBuf {
    let base = GitOdb::open(root)
        .map(|odb| odb.git_common_dir())
        .unwrap_or_else(|| root.join(".git"));
    base.join("soll").join("traces")
}

fn entry_path(root: &Path, test: &str) -> PathBuf {
    traces_dir(root).join(format!("{:016x}.bin", xxh3_64(test.as_bytes())))
}

/// Serializes an entry to postcard bytes.
pub fn serialize_entry(entry: &TraceEntry) -> io::Result<Vec<u8>> {
    postcard::to_allocvec(entry).map_err(io::Error::other)
}

/// Deserializes an entry from postcard bytes.
///
/// Returns `Ok(None)` when the stored schema version is not
/// [`TRACE_STORE_SCHEMA_VERSION`]. Returns `Err` for bytes that do not decode.
pub fn deserialize_entry(bytes: &[u8]) -> io::Result<Option<TraceEntry>> {
    let entry: TraceEntry = postcard::from_bytes(bytes).map_err(io::Error::other)?;
    if entry.schema_version != TRACE_STORE_SCHEMA_VERSION {
        return Ok(None);
    }
    Ok(Some(entry))
}

/// Writes the entry of a test file and replaces an earlier entry.
///
/// The write goes to a temporary file first, so a reader sees the old entry or
/// the new entry.
pub fn write_entry(root: &Path, entry: &TraceEntry) -> io::Result<()> {
    let path = entry_path(root, &entry.test);
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("trace entry path has no parent"))?;
    std::fs::create_dir_all(dir)?;
    let bytes = serialize_entry(entry)?;
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(&bytes)?;
    drop(file);
    std::fs::rename(&temporary, &path)
}

/// Reads the entry of a test file.
///
/// Returns `Ok(None)` when no entry exists, when the schema version differs, or
/// when the file belongs to another test path with the same name hash.
pub fn read_entry(root: &Path, test: &str) -> io::Result<Option<TraceEntry>> {
    let bytes = match std::fs::read(entry_path(root, test)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(deserialize_entry(&bytes)?.filter(|entry| entry.test == test))
}

/// Removes the entry of a test file. A missing entry is not an error.
pub fn remove_entry(root: &Path, test: &str) -> io::Result<()> {
    match std::fs::remove_file(entry_path(root, test)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Reads each usable entry of the store, sorted by test path. A file that does
/// not decode is skipped.
pub fn read_all_entries(root: &Path) -> io::Result<Vec<TraceEntry>> {
    let dir = match std::fs::read_dir(traces_dir(root)) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut entries: Vec<TraceEntry> = dir
        .flatten()
        .filter(|file| file.path().extension().and_then(|e| e.to_str()) == Some("bin"))
        .filter_map(|file| std::fs::read(file.path()).ok())
        .filter_map(|bytes| deserialize_entry(&bytes).ok().flatten())
        .collect();
    entries.sort_by(|a, b| a.test.cmp(&b.test));
    Ok(entries)
}
