use filescope_core::vfs::MemoryFs;
use filescope_resolver::extension_probing::{
    probe_extensions, INDEX_FILES, JS_REMAP, TYPESCRIPT_EXTENSIONS,
};
use std::path::Path;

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
    let mut fs = MemoryFs::new();
    fs.add_file("/project/utils.ts", "");
    let result = probe_extensions(Path::new("/project/utils"), &fs);
    assert_eq!(result, Some(Path::new("/project/utils.ts").to_path_buf()));
}

#[test]
fn extension_probing_finds_tsx_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/component.tsx", "");
    let result = probe_extensions(Path::new("/project/component"), &fs);
    assert_eq!(
        result,
        Some(Path::new("/project/component.tsx").to_path_buf())
    );
}

#[test]
fn extension_probing_finds_dts_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/types.d.ts", "");
    let result = probe_extensions(Path::new("/project/types"), &fs);
    assert_eq!(result, Some(Path::new("/project/types.d.ts").to_path_buf()));
}

#[test]
fn extension_probing_ts_preferred_over_tsx() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/utils.ts", "");
    fs.add_file("/project/utils.tsx", "");
    let result = probe_extensions(Path::new("/project/utils"), &fs);
    assert_eq!(result, Some(Path::new("/project/utils.ts").to_path_buf()));
}

#[test]
fn extension_probing_finds_index_ts() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/queries/index.ts", "");
    let result = probe_extensions(Path::new("/project/queries"), &fs);
    assert_eq!(
        result,
        Some(Path::new("/project/queries/index.ts").to_path_buf())
    );
}

#[test]
fn extension_probing_finds_index_tsx() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/components/index.tsx", "");
    let result = probe_extensions(Path::new("/project/components"), &fs);
    assert_eq!(
        result,
        Some(Path::new("/project/components/index.tsx").to_path_buf())
    );
}

#[test]
fn extension_probing_extension_preferred_over_index() {
    let mut fs = MemoryFs::new();
    // Both utils.ts and utils/index.ts exist — extension match wins.
    fs.add_file("/project/utils.ts", "");
    fs.add_file("/project/utils/index.ts", "");
    let result = probe_extensions(Path::new("/project/utils"), &fs);
    assert_eq!(result, Some(Path::new("/project/utils.ts").to_path_buf()));
}

#[test]
fn extension_probing_no_match_returns_none() {
    let fs = MemoryFs::new();
    let result = probe_extensions(Path::new("/project/nonexistent"), &fs);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_exact_ts_file_exists() {
    // If the base path itself already has an extension and exists, probe_extensions
    // should still try appending extensions (it works on extensionless bases).
    let mut fs = MemoryFs::new();
    // foo.bar.ts exists
    fs.add_file("/project/foo.bar.ts", "");
    let result = probe_extensions(Path::new("/project/foo.bar"), &fs);
    assert_eq!(result, Some(Path::new("/project/foo.bar.ts").to_path_buf()));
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

// -- JS->TS remapping via probe_extensions --

#[test]
fn extension_probing_js_to_ts() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/foo.ts", "");
    let result = probe_extensions(Path::new("/project/foo.js"), &fs);
    assert_eq!(result, Some(Path::new("/project/foo.ts").to_path_buf()));
}

#[test]
fn extension_probing_js_to_tsx_fallback() {
    // When .ts doesn't exist but .tsx does, .js should resolve to .tsx.
    let mut fs = MemoryFs::new();
    fs.add_file("/project/component.tsx", "");
    let result = probe_extensions(Path::new("/project/component.js"), &fs);
    assert_eq!(
        result,
        Some(Path::new("/project/component.tsx").to_path_buf())
    );
}

#[test]
fn extension_probing_js_to_dts_fallback() {
    // When neither .ts nor .tsx exists but .d.ts does.
    let mut fs = MemoryFs::new();
    fs.add_file("/project/types.d.ts", "");
    let result = probe_extensions(Path::new("/project/types.js"), &fs);
    assert_eq!(result, Some(Path::new("/project/types.d.ts").to_path_buf()));
}

#[test]
fn extension_probing_jsx_to_tsx() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/widget.tsx", "");
    let result = probe_extensions(Path::new("/project/widget.jsx"), &fs);
    assert_eq!(result, Some(Path::new("/project/widget.tsx").to_path_buf()));
}

#[test]
fn extension_probing_mjs_to_mts() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/util.mts", "");
    let result = probe_extensions(Path::new("/project/util.mjs"), &fs);
    assert_eq!(result, Some(Path::new("/project/util.mts").to_path_buf()));
}

#[test]
fn extension_probing_cjs_to_cts() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/config.cts", "");
    let result = probe_extensions(Path::new("/project/config.cjs"), &fs);
    assert_eq!(result, Some(Path::new("/project/config.cts").to_path_buf()));
}

#[test]
fn extension_probing_js_no_ts_match_returns_none() {
    // If .js extension is recognised but no TS counterpart exists, return None.
    // Must NOT try foo.js.ts (the old extensionless behaviour).
    let fs = MemoryFs::new();
    let result = probe_extensions(Path::new("/project/missing.js"), &fs);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_js_does_not_try_js_ts() {
    // Ensure ./foo.js does NOT resolve to ./foo.js.ts — that's the old broken path.
    let mut fs = MemoryFs::new();
    fs.add_file("/project/foo.js.ts", "");
    // foo.js.ts exists, but foo.ts doesn't — should return None because
    // JS remapping strips .js and only tries .ts/.tsx/.d.ts on "foo".
    let result = probe_extensions(Path::new("/project/foo.js"), &fs);
    assert_eq!(result, None);
}

#[test]
fn extension_probing_js_index_fallback() {
    // import "./utils/index.js" should resolve to ./utils/index.ts
    let mut fs = MemoryFs::new();
    fs.add_file("/project/utils/index.ts", "");
    let result = probe_extensions(Path::new("/project/utils/index.js"), &fs);
    assert_eq!(
        result,
        Some(Path::new("/project/utils/index.ts").to_path_buf())
    );
}
