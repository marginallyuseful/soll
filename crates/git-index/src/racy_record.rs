use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use bstr::BString;

use crate::parse::{GitIndex, IndexIdentity};

const MAGIC: &[u8; 8] = b"SOLLRCY1";
const RECORD_FILE: &str = "racy-verified.bin";
const IDENTITY_LEN: usize = 4 + 4 + 8 + 20;

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tick {
    pub sec: i64,
    pub nsec: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub mtime: Tick,
    pub ctime: Tick,
    pub size: u64,
    pub ino: u64,
}

impl FileStamp {
    pub fn is_older_than(&self, tick: Tick) -> bool {
        self.mtime < tick && self.ctime < tick
    }
}

pub fn stamp_of(meta: &Metadata) -> FileStamp {
    FileStamp {
        mtime: Tick {
            sec: meta.mtime(),
            nsec: meta.mtime_nsec(),
        },
        ctime: Tick {
            sec: meta.ctime(),
            nsec: meta.ctime_nsec(),
        },
        size: meta.size(),
        ino: meta.ino(),
    }
}

pub fn filesystem_clock(dir: &Path) -> Option<Tick> {
    let probe = dir.join(format!(
        "racy-probe.{}.{}",
        std::process::id(),
        PROBE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|file| file.metadata());
    let _ = std::fs::remove_file(&probe);
    let meta = created.ok()?;
    Some(Tick {
        sec: meta.mtime(),
        nsec: meta.mtime_nsec(),
    })
}

#[derive(Debug, Clone)]
struct StoredEntry {
    path_start: usize,
    path_len: usize,
    stamp: FileStamp,
    oid: [u8; 20],
}

#[derive(Debug, Clone)]
pub struct RacyRecord {
    identity: IndexIdentity,
    paths: Vec<u8>,
    entries: Vec<StoredEntry>,
    sorted: bool,
}

impl RacyRecord {
    pub fn for_index(index: &GitIndex) -> Option<Self> {
        Some(RacyRecord {
            identity: index.identity()?,
            paths: Vec::new(),
            entries: Vec::new(),
            sorted: true,
        })
    }

    pub fn load(dir: &Path, index: &GitIndex) -> Option<Self> {
        let empty = Self::for_index(index)?;
        let stored = std::fs::read(dir.join(RECORD_FILE))
            .ok()
            .and_then(|bytes| decode(&bytes));
        Some(match stored {
            Some(stored) if stored.identity == empty.identity => stored,
            _ => empty,
        })
    }

    pub fn insert(&mut self, path: BString, stamp: FileStamp, oid: [u8; 20]) {
        self.entries.push(StoredEntry {
            path_start: self.paths.len(),
            path_len: path.len(),
            stamp,
            oid,
        });
        self.paths.extend_from_slice(&path);
        self.sorted = false;
    }

    pub fn is_verified(&self, path: &BString, stamp: &FileStamp, oid: &[u8; 20]) -> bool {
        let found = if self.sorted {
            self.entries
                .binary_search_by(|entry| self.path_of(entry).cmp(path.as_slice()))
                .ok()
                .map(|position| &self.entries[position])
        } else {
            self.entries
                .iter()
                .rev()
                .find(|entry| self.path_of(entry) == path.as_slice())
        };
        found.is_some_and(|entry| entry.stamp == *stamp && entry.oid == *oid)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn save(&self, dir: &Path) {
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = dir.join(format!("{RECORD_FILE}.tmp.{}", std::process::id()));
        if std::fs::write(&tmp, self.encode()).is_ok()
            && std::fs::rename(&tmp, dir.join(RECORD_FILE)).is_err()
        {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    fn path_of(&self, entry: &StoredEntry) -> &[u8] {
        &self.paths[entry.path_start..entry.path_start + entry.path_len]
    }

    fn encode(&self) -> Vec<u8> {
        let mut order: Vec<&StoredEntry> = self.entries.iter().collect();
        order.sort_by(|a, b| self.path_of(a).cmp(self.path_of(b)));
        let mut out = Vec::with_capacity(
            MAGIC.len() + IDENTITY_LEN + 4 + self.paths.len() + order.len() * 76,
        );
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.identity.mtime_sec.to_le_bytes());
        out.extend_from_slice(&self.identity.mtime_nsec.to_le_bytes());
        out.extend_from_slice(&self.identity.len.to_le_bytes());
        out.extend_from_slice(&self.identity.checksum);
        out.extend_from_slice(&(order.len() as u32).to_le_bytes());
        for entry in order {
            out.extend_from_slice(&(entry.path_len as u32).to_le_bytes());
            out.extend_from_slice(self.path_of(entry));
            for value in [
                entry.stamp.mtime.sec,
                entry.stamp.mtime.nsec,
                entry.stamp.ctime.sec,
                entry.stamp.ctime.nsec,
                entry.stamp.size as i64,
                entry.stamp.ino as i64,
            ] {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.extend_from_slice(&entry.oid);
        }
        out
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

fn decode(bytes: &[u8]) -> Option<RacyRecord> {
    let mut reader = Reader(bytes);
    if reader.take(MAGIC.len())? != MAGIC {
        return None;
    }
    let identity = IndexIdentity {
        mtime_sec: reader.u32()?,
        mtime_nsec: reader.u32()?,
        len: reader.i64()? as u64,
        checksum: reader.take(20)?.try_into().ok()?,
    };
    let count = reader.u32()? as usize;
    let mut paths = Vec::with_capacity(bytes.len());
    let mut entries = Vec::with_capacity(count.min(1 << 20));
    for _ in 0..count {
        let path_len = reader.u32()? as usize;
        let path_start = paths.len();
        paths.extend_from_slice(reader.take(path_len)?);
        let stamp = FileStamp {
            mtime: Tick {
                sec: reader.i64()?,
                nsec: reader.i64()?,
            },
            ctime: Tick {
                sec: reader.i64()?,
                nsec: reader.i64()?,
            },
            size: reader.i64()? as u64,
            ino: reader.i64()? as u64,
        };
        let oid: [u8; 20] = reader.take(20)?.try_into().ok()?;
        entries.push(StoredEntry {
            path_start,
            path_len,
            stamp,
            oid,
        });
    }
    Some(RacyRecord {
        identity,
        paths,
        entries,
        sorted: true,
    })
}
