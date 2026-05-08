//! Probe each candidate `gix-*` crate against our needs.
//!
//! We want to know, for each:
//!   - does the API compose with our 8-byte content keys (vs git's 20/32-byte SHA)?
//!   - does it solve a problem we'd otherwise vendor?
//!   - what's the dependency cost?
//!
//! Each section is gated behind cfg checks to localise failures.

use std::path::Path;

fn try_gix_tempfile(workdir: &Path) {
    println!("--- gix-tempfile ---");
    use gix_tempfile::{AutoRemove, ContainingDirectory};
    let dest = workdir.join("loose/aa/aabbccddeeff0011");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();

    // Initialise the signal handler / atexit machinery.
    gix_tempfile::signal::setup(Default::default());

    let mut handle = gix_tempfile::new(
        dest.parent().unwrap(),
        ContainingDirectory::Exists,
        AutoRemove::Tempfile,
    )
    .expect("create tempfile");

    use std::io::Write;
    handle.with_mut(|f| f.write_all(b"hello via gix-tempfile")).unwrap().unwrap();

    let _final = handle.persist(&dest).expect("persist");
    let read = std::fs::read(&dest).unwrap();
    println!("  persisted {} bytes via gix-tempfile", read.len());
    println!("  payload: {:?}", String::from_utf8_lossy(&read));
}

fn try_gix_lock(workdir: &Path) {
    println!("--- gix-lock ---");
    use gix_lock::Marker;
    use gix_lock::acquire::Fail;
    use std::time::Duration;

    let resource = workdir.join("compaction.target");
    std::fs::write(&resource, b"some pack list").unwrap();

    // Acquire an advisory lock by creating "<resource>.lock". Behaves like
    // git's gc.pid: a sentinel file that other compactors check before running.
    let _marker: Marker = gix_lock::Marker::acquire_to_hold_resource(
        &resource,
        Fail::AfterDurationWithBackoff(Duration::from_millis(100)),
        None,
    )
    .expect("acquire lock");
    println!("  acquired marker lock for {}", resource.display());

    // A second acquire should fail immediately with Immediately variant.
    let second = gix_lock::Marker::acquire_to_hold_resource(
        &resource,
        Fail::Immediately,
        None,
    );
    match second {
        Ok(_) => panic!("expected lock contention"),
        Err(e) => println!("  second acquire correctly failed: {e}"),
    }
}

fn try_gix_hash() {
    println!("--- gix-hash ---");
    use gix_hash::Kind;
    println!("  Kind::Sha1 size: {}", Kind::Sha1.len_in_bytes());
    let oid = gix_hash::ObjectId::null(Kind::Sha1);
    println!("  null oid: {}", oid);
    // Our keys are 8 bytes; gix-hash supports 20 or 32. So if we want to reuse
    // gix-pack, we'd need to embed our 8 bytes inside a 20-byte ObjectId
    // (e.g. left-padded with zeros). Lossy and ugly but mechanically possible.
}

fn try_gix_pack_format(_workdir: &Path) {
    println!("--- gix-pack (format compatibility) ---");
    // gix-pack reads/writes git pack format, which is:
    //   - hashed by sha1/sha256 (20/32 bytes), not arbitrary 8-byte keys
    //   - object payloads are git's "<type> <size>\0<bytes>" framing
    //   - delta encoding assumes repeated near-duplicate blobs (blob versions)
    //
    // Repurposing it requires:
    //   1. shoehorning our 8-byte keys into 20-byte ObjectIds (zero-pad),
    //   2. wrapping `postcard(CachedFileFact)` in a fake `Blob` git object,
    //   3. accepting deflate compression (we'd prefer zstd).
    //
    // Net: technically possible, but the pack files would be inscrutable to
    // git tooling and the wrapping overhead negates most "drop-in" benefit.
    println!("  (analysis only — see comment in source)");
}

fn main() {
    let tmp = tempfile::TempDir::new().unwrap();
    println!("workdir: {}", tmp.path().display());
    try_gix_tempfile(tmp.path());
    try_gix_lock(tmp.path());
    try_gix_hash();
    try_gix_pack_format(tmp.path());
}
