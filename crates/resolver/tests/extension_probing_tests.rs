use filescope_core::vfs::OsFs;
use filescope_resolver::extension_probing::{
    probe_extensions, INDEX_FILES, JS_REMAP, TYPESCRIPT_EXTENSIONS,
};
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
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_finds_tsx_file() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("component");
    fs::write(dir.path().join("component.tsx"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("component.tsx")));
}

#[test]
fn extension_probing_finds_dts_file() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("types");
    fs::write(dir.path().join("types.d.ts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("types.d.ts")));
}

#[test]
fn extension_probing_ts_preferred_over_tsx() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("utils");
    fs::write(dir.path().join("utils.ts"), "").unwrap();
    fs::write(dir.path().join("utils.tsx"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_finds_index_ts() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("queries");
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("index.ts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(base.join("index.ts")));
}

#[test]
fn extension_probing_finds_index_tsx() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("components");
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("index.tsx"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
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
    let result = probe_extensions(&dir.path().join("utils"), &OsFs);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn extension_probing_no_match_returns_none() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("nonexistent");
    let result = probe_extensions(&base, &OsFs);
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
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("foo.bar.ts")));
}

// -- JS_REMAP constant --

#[test]
fn extension_probing_js_remap_contains_js() {
    assert!(JS_REMAP.iter().any(|(ext, _)| *ext == ".js"));
}

#[test]
fn extension_probing_js_remap_contains_jsx() {
    assert!(JS_REMAP.iter().any(|(ext, _)| *ext == ".jsx"));
}

#[test]
fn extension_probing_js_remap_contains_mjs() {
    assert!(JS_REMAP.iter().any(|(ext, _)| *ext == ".mjs"));
}

#[test]
fn extension_probing_js_remap_contains_cjs() {
    assert!(JS_REMAP.iter().any(|(ext, _)| *ext == ".cjs"));
}

// -- JS→TS remapping via probe_extensions --

#[test]
fn extension_probing_js_to_ts() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("foo.js");
    fs::write(dir.path().join("foo.ts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("foo.ts")));
}

#[test]
fn extension_probing_js_to_tsx_fallback() {
    // When .ts doesn't exist but .tsx does, .js should resolve to .tsx.
    let dir = tempdir().unwrap();
    let base = dir.path().join("component.js");
    fs::write(dir.path().join("component.tsx"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("component.tsx")));
}

#[test]
fn extension_probing_js_to_dts_fallback() {
    // When neither .ts nor .tsx exists but .d.ts does.
    let dir = tempdir().unwrap();
    let base = dir.path().join("types.js");
    fs::write(dir.path().join("types.d.ts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("types.d.ts")));
}

#[test]
fn extension_probing_jsx_to_tsx() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("widget.jsx");
    fs::write(dir.path().join("widget.tsx"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("widget.tsx")));
}

#[test]
fn extension_probing_mjs_to_mts() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("util.mjs");
    fs::write(dir.path().join("util.mts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("util.mts")));
}

#[test]
fn extension_probing_cjs_to_cts() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("config.cjs");
    fs::write(dir.path().join("config.cts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(dir.path().join("config.cts")));
}

#[test]
fn extension_probing_js_no_ts_match_returns_none() {
    // If .js extension is recognised but no TS counterpart exists, return None.
    // Must NOT try foo.js.ts (the old extensionless behaviour).
    let dir = tempdir().unwrap();
    let base = dir.path().join("missing.js");
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_js_does_not_try_js_ts() {
    // Ensure ./foo.js does NOT resolve to ./foo.js.ts — that's the old broken path.
    let dir = tempdir().unwrap();
    let base = dir.path().join("foo.js");
    fs::write(dir.path().join("foo.js.ts"), "").unwrap();
    // foo.js.ts exists, but foo.ts doesn't — should return None because
    // JS remapping strips .js and only tries .ts/.tsx/.d.ts on "foo".
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_js_index_fallback() {
    // import "./utils/index.js" should resolve to ./utils/index.ts
    let dir = tempdir().unwrap();
    let utils_dir = dir.path().join("utils");
    fs::create_dir_all(&utils_dir).unwrap();
    let base = dir.path().join("utils/index.js");
    fs::write(utils_dir.join("index.ts"), "").unwrap();
    let result = probe_extensions(&base, &OsFs);
    assert_eq!(result, Some(utils_dir.join("index.ts")));
}
