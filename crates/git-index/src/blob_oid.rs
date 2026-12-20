use std::path::Path;

pub fn blob_oid(content: &[u8]) -> [u8; 20] {
    let mut hasher = sha1_smol::Sha1::new();
    hasher.update(format!("blob {}\0", content.len()).as_bytes());
    hasher.update(content);
    hasher.digest().bytes()
}

pub fn file_has_blob_oid(path: &Path, oid: &[u8; 20]) -> bool {
    content_of_entry(path).is_some_and(|content| blob_oid(&content) == *oid)
}

fn content_of_entry(path: &Path) -> Option<Vec<u8>> {
    if std::fs::symlink_metadata(path)
        .ok()?
        .file_type()
        .is_symlink()
    {
        use std::os::unix::ffi::OsStrExt;
        return std::fs::read_link(path)
            .ok()
            .map(|target| target.as_os_str().as_bytes().to_vec());
    }
    std::fs::read(path).ok()
}
