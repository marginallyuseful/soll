//! Drill into where the time goes for loose writes/reads.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use tempfile::TempDir;

const N: u32 = 5_000;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes();
    let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); }
    v.truncate(256); v
}
fn hex(k: &[u8; 8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(16);
    for b in k { let _ = write!(s, "{b:02x}"); } s
}

fn populate(root: &PathBuf) {
    for s in 0..N {
        let k = key(s);
        let h = hex(&k);
        let dir = root.join(&h[..2]);
        fs::create_dir_all(&dir).unwrap();
        let final_path = dir.join(&h);
        // Approach: tempfile + rename, no fsync.
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).unwrap();
        tmp.write_all(&payload(s)).unwrap();
        tmp.persist(&final_path).unwrap();
    }
}

fn populate_no_tempfile(root: &PathBuf) {
    // Simpler: write directly to <key>.tmp, then rename. Save tempfile overhead.
    for s in 0..N {
        let k = key(s);
        let h = hex(&k);
        let dir = root.join(&h[..2]);
        fs::create_dir_all(&dir).unwrap();
        let final_path = dir.join(&h);
        let tmp_path = dir.join(format!("{h}.tmp"));
        fs::write(&tmp_path, &payload(s)).unwrap();
        fs::rename(&tmp_path, &final_path).unwrap();
    }
}

fn populate_no_rename(root: &PathBuf) {
    // Direct write, no atomicity. Lower bound on filesystem cost.
    for s in 0..N {
        let k = key(s);
        let h = hex(&k);
        let dir = root.join(&h[..2]);
        fs::create_dir_all(&dir).unwrap();
        let final_path = dir.join(&h);
        fs::write(&final_path, &payload(s)).unwrap();
    }
}

fn populate_one_file(path: &PathBuf) {
    // All blobs concatenated into one file with a tiny in-memory index.
    use std::io::BufWriter;
    let f = fs::File::create(path).unwrap();
    let mut w = BufWriter::with_capacity(1 << 16, f);
    for s in 0..N {
        let k = key(s);
        let pl = payload(s);
        // [8 key][4 len][bytes]
        w.write_all(&k).unwrap();
        w.write_all(&(pl.len() as u32).to_le_bytes()).unwrap();
        w.write_all(&pl).unwrap();
    }
    w.flush().unwrap();
}

fn read_all(root: &PathBuf) {
    for s in 0..N {
        let k = key(s); let h = hex(&k);
        let p = root.join(&h[..2]).join(&h);
        let _ = fs::read(&p).unwrap();
    }
}

fn read_one_file(path: &PathBuf) {
    use std::collections::HashMap;
    use memmap2::Mmap;
    // Pass 1: build hash → offset/len index.
    let f = fs::File::open(path).unwrap();
    let mmap = unsafe { Mmap::map(&f).unwrap() };
    let mut index: HashMap<[u8; 8], (usize, usize)> = HashMap::new();
    let mut off = 0usize;
    while off + 12 <= mmap.len() {
        let mut k = [0u8; 8]; k.copy_from_slice(&mmap[off..off+8]); off += 8;
        let len = u32::from_le_bytes(mmap[off..off+4].try_into().unwrap()) as usize; off += 4;
        index.insert(k, (off, len));
        off += len;
    }
    // Now read every key.
    let mut sum = 0u64;
    for s in 0..N {
        let k = key(s);
        let (o, l) = index[&k];
        sum = sum.wrapping_add(mmap[o] as u64).wrapping_add(l as u64);
    }
    std::hint::black_box(sum);
}

fn time<F: FnOnce()>(label: &str, f: F) -> std::time::Duration {
    let t = Instant::now(); f(); let d = t.elapsed();
    println!("  {label}: {:?} ({:?} / op)", d, d / N);
    d
}

fn main() {
    let tmp = TempDir::new().unwrap();

    println!("populate ({} blobs of 256 B):", N);
    let r1 = tmp.path().join("a"); time("tempfile + persist (no fsync)", || populate(&r1));
    let r2 = tmp.path().join("b"); time("write+rename via fs::write", || populate_no_tempfile(&r2));
    let r3 = tmp.path().join("c"); time("direct fs::write (no atomicity)", || populate_no_rename(&r3));
    let pf = tmp.path().join("packfile.bin"); time("single packfile (BufWriter)", || populate_one_file(&pf));

    println!("\nread ({} ops, warm):", N);
    time("loose read (tempfile dir)", || read_all(&r1));
    time("packfile mmap + index probe", || read_one_file(&pf));
}
