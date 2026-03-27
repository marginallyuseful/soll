use filescope_resolver::extension_probing::{probe_extensions, INDEX_FILES, TYPESCRIPT_EXTENSIONS};
use std::fs;
use tempfile::tempdir;

// -- constants --

#[test]
fn extension_probing_ts_extensions_defined() {
    assert!(TYPESCRIPT_EXTENSIONS.contains(&".ts"));
    assert!(TYPESCRIPT_EXTENSIONS.contains(&".tsx"));
    assert!(TYPESCRIPT_EXTENSIONS.contains(&".d.ts"));
}

#[test]
fn extension_probing_index_files_defined() {
    assert!(INDEX_FILES.contains(&"index.ts"));
    assert!(INDEX_FILES.contains(&"index.tsx"));
}

// -- probe_extensions --

#[test]
fn extension_probing_finds_ts_file() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("utils");
    fs::write(dir.path().join("utils.ts"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_finds_tsx_file() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("component");
    fs::write(dir.path().join("component.tsx"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(dir.path().join("component.tsx")));
}

#[test]
fn extension_probing_finds_dts_file() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("types");
    fs::write(dir.path().join("types.d.ts"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(dir.path().join("types.d.ts")));
}

#[test]
fn extension_probing_ts_preferred_over_tsx() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("utils");
    fs::write(dir.path().join("utils.ts"), "").unwrap();
    fs::write(dir.path().join("utils.tsx"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_finds_index_ts() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("queries");
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("index.ts"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(base.join("index.ts")));
}

#[test]
fn extension_probing_finds_index_tsx() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("components");
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("index.tsx"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(base.join("index.tsx")));
}

#[test]
fn extension_probing_extension_preferred_over_index() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("utils");
    // Both utils.ts and utils/index.ts exist — extension match wins.
    fs::write(dir.path().join("utils.ts"), "").unwrap();
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("index.ts"), "").unwrap();
    let result = probe_extensions(&dir.path().join("utils"));
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_no_match_returns_none() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("nonexistent");
    let result = probe_extensions(&base);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_exact_ts_file_exists() {
    // If the base path itself already has an extension and exists, probe_extensions
    // should still try appending extensions (it works on extensionless bases).
    let dir = tempdir().unwrap();
    let base = dir.path().join("foo.bar");
    // foo.bar.ts exists
    fs::write(dir.path().join("foo.bar.ts"), "").unwrap();
    let result = probe_extensions(&base);
    assert_eq!(result, Some(dir.path().join("foo.bar.ts")));
}
