//! Extension probing for TypeScript module resolution.
//!
//! Given a bare specifier like `./utils`, tries candidate extensions
//! (`.ts`, `.tsx`, `.d.ts`, `/index.ts`, `/index.tsx`) until a file is
//! found on disk. Also handles JS->TS extension remapping for modern
//! ESM-style TypeScript projects that use `.js` extensions in import
//! specifiers. Implements the probing order defined by TypeScript's
//! `bundler` module resolution.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use soll_core::vfs::Vfs;

/// Pre-built reverse index mapping specifier keys to resolved file paths.
///
/// Maps extensionless stems, JS-remap keys (e.g. `"foo.js"` -> `"foo.ts"`),
/// and directory-index keys (e.g. `"utils"` -> `"utils/index.ts"`) to the
/// resolved path string. Collapses up to 5 hash probes per specifier into
/// a single O(1) lookup.
///
/// Built once from the discovery file set via [`build_extension_index`] and
/// shared immutably across the entire pipeline execution.
pub type ExtensionIndex = FxHashMap<String, String>;

/// File extensions tried when resolving a TypeScript import without an
/// explicit extension. Ordered by priority -- `.ts` is tried first.
pub const TYPESCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".d.ts"];

/// TypeScript-family extensions that indicate the specifier already has a
/// concrete extension and should be checked as-is before any probing.
/// Ordered longest-first so `.d.mts` is matched before `.mts`, etc.
pub const TS_EXTENSIONS: &[&str] = &[".d.mts", ".d.cts", ".d.ts", ".mts", ".cts", ".tsx", ".ts"];

/// Index file names tried when the base path is a directory.
/// Checked after extension probing fails.
pub const INDEX_FILES: &[&str] = &["index.ts", "index.tsx"];

/// JS-family extension to TS-family extension remapping table.
///
/// Modern TypeScript projects using `moduleResolution: "bundler"` or
/// `"node16"` write `.js` extensions in import specifiers even though the
/// source files are `.ts`. This table maps each JS extension to the TS
/// extensions that should be probed after stripping the JS suffix.
pub const JS_REMAP: &[(&str, &[&str])] = &[
    (".js", &[".ts", ".tsx", ".d.ts"]),
    (".jsx", &[".tsx", ".d.ts"]),
    (".mjs", &[".mts", ".d.mts"]),
    (".cjs", &[".cts", ".d.cts"]),
];

/// Probes the filesystem for a TypeScript file matching `base`.
///
/// Tries, in order:
/// 0. If `base` already has a recognized TS extension, check it as-is.
/// 1. If `base` has a JS-family extension (`.js`, `.jsx`, `.mjs`, `.cjs`),
///    strip it and probe TS counterparts (e.g. `.js` -> `.ts`, `.tsx`, `.d.ts`).
///    For `.js`, also tries index files in the stripped stem as a directory.
///    Returns `None` immediately if no TS match is found (does not fall through).
/// 2. Otherwise (extensionless specifier): `base.ts`, `base.tsx`, `base.d.ts`
/// 3. `base/index.ts`, `base/index.tsx`
///
/// Returns the first path that exists on disk, or `None` if no match is found.
///
/// Filesystem access goes through the provided [`Vfs`] trait object,
/// enabling in-memory testing without touching the real disk.
pub fn probe_extensions(base: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    let base_str = base.as_os_str().to_string_lossy();

    // 0. If base already has a recognized TS extension, check it as-is.
    //    This handles explicit-extension imports like `./auth.ts` used with
    //    moduleResolution "node16" / "nodenext" / "bundler".
    if has_ts_extension(&base_str) {
        return if vfs.is_file(base) {
            Some(base.to_path_buf())
        } else {
            None
        };
    }

    // 1. Check if base has a JS-family extension that needs remapping.
    for &(js_ext, ts_exts) in JS_REMAP {
        if let Some(stem) = base_str.strip_suffix(js_ext) {
            for ts_ext in ts_exts {
                let candidate = PathBuf::from(format!("{}{}", stem, ts_ext));
                if vfs.is_file(&candidate) {
                    return Some(candidate);
                }
            }
            // Also try index files for .js (e.g. import "./utils/index.js")
            if js_ext == ".js" {
                let stem_path = Path::new(stem);
                for index in INDEX_FILES {
                    let candidate = stem_path.join(index);
                    if vfs.is_file(&candidate) {
                        return Some(candidate);
                    }
                }
            }
            // Had a JS ext but no TS match found -- don't fall through to
            // extensionless probing (that would incorrectly try foo.js.ts).
            return None;
        }
    }

    // 2. Extensionless specifier -- try appending each extension to the base path.
    for ext in TYPESCRIPT_EXTENSIONS {
        let candidate = PathBuf::from(format!("{}{}", base_str, ext));
        if vfs.is_file(&candidate) {
            return Some(candidate);
        }
    }

    // 3. Try index files inside the base path as a directory.
    for index in INDEX_FILES {
        let candidate = base.join(index);
        if vfs.is_file(&candidate) {
            return Some(candidate);
        }
    }

    None
}

/// Probes a pre-built string set for a TypeScript file matching `base`.
///
/// Uses an [`FxHashSet<String>`] for O(1) membership testing instead of
/// per-path VFS stat calls. The set stores normalised path strings with
/// OS-native separators, built via [`normalize_path`] at the call site.
///
/// The caller must ensure `base` is already normalised (no `.` or `..`
/// segments). Use [`normalize_path`] before calling when the base may
/// contain traversal segments (e.g. from `dir.join("../sibling")`).
///
/// Candidates are built in a reusable [`String`] buffer using forward-slash
/// (`/`) separators for directory joins, matching the root-relative path
/// convention used throughout the file set and extension index.
///
/// Probing order matches [`probe_extensions`]:
/// 0. If `base` already has a recognized TS extension, check it as-is.
/// 1. JS-family → TS-family extension remapping (no fall-through on JS miss).
/// 2. Extensionless: append `.ts`, `.tsx`, `.d.ts`.
/// 3. Index file: `base/index.ts`, `base/index.tsx`.
pub fn probe_extensions_with_set(base: &str, file_set: &FxHashSet<String>) -> Option<String> {
    // 0. If base already has a recognized TS extension, check it as-is.
    if has_ts_extension(base) {
        return if file_set.contains(base) {
            Some(base.to_owned())
        } else {
            None
        };
    }

    let sep = '/';
    // Reusable buffer — longest suffix is "/index.tsx" (10 chars).
    let mut buf = String::with_capacity(base.len() + 12);

    // 1. Check if base has a JS-family extension that needs remapping.
    for &(js_ext, ts_exts) in JS_REMAP {
        if let Some(stem) = base.strip_suffix(js_ext) {
            for ts_ext in ts_exts {
                buf.clear();
                buf.push_str(stem);
                buf.push_str(ts_ext);
                if file_set.contains(buf.as_str()) {
                    return Some(buf);
                }
            }
            // Also try index files for .js (e.g. import "./utils/index.js")
            if js_ext == ".js" {
                for index in INDEX_FILES {
                    buf.clear();
                    buf.push_str(stem);
                    buf.push(sep);
                    buf.push_str(index);
                    if file_set.contains(buf.as_str()) {
                        return Some(buf);
                    }
                }
            }
            // Had a JS ext but no TS match found — don't fall through.
            return None;
        }
    }

    // 2. Extensionless specifier — try appending each extension to the base path.
    buf.push_str(base);
    let base_len = buf.len();
    for ext in TYPESCRIPT_EXTENSIONS {
        buf.truncate(base_len);
        buf.push_str(ext);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }

    // 3. Try index files inside the base path as a directory.
    for index in INDEX_FILES {
        buf.truncate(base_len);
        buf.push(sep);
        buf.push_str(index);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }

    None
}

/// Like [`probe_extensions_with_set`] but accepts pre-split `dir` and
/// `specifier` parts, building the base path inside the reusable buffer
/// to avoid an external allocation.
///
/// The caller must ensure neither `dir` nor `specifier` contains `.` or
/// `..` segments. When the specifier has `..`, normalise first and call
/// [`probe_extensions_with_set`] with the full normalised base instead.
pub fn probe_extensions_with_set_parts(
    dir: &str,
    specifier: &str,
    file_set: &FxHashSet<String>,
) -> Option<String> {
    let sep = '/';

    // Build base inside the reusable buffer — one allocation for everything.
    let base_cap = if dir.is_empty() {
        specifier.len()
    } else {
        dir.len() + 1 + specifier.len()
    };
    let mut buf = String::with_capacity(base_cap + 12);
    if !dir.is_empty() {
        buf.push_str(dir);
        buf.push(sep);
    }
    buf.push_str(specifier);
    let base_len = buf.len();

    // 0. If base already has a recognized TS extension, check it as-is.
    if has_ts_extension(&buf) {
        return if file_set.contains(buf.as_str()) {
            Some(buf)
        } else {
            None
        };
    }

    // 1. Check if base has a JS-family extension that needs remapping.
    for &(js_ext, ts_exts) in JS_REMAP {
        if buf[..base_len].ends_with(js_ext) {
            let stem_len = base_len - js_ext.len();
            for ts_ext in ts_exts {
                buf.truncate(stem_len);
                buf.push_str(ts_ext);
                if file_set.contains(buf.as_str()) {
                    return Some(buf);
                }
            }
            if js_ext == ".js" {
                for index in INDEX_FILES {
                    buf.truncate(stem_len);
                    buf.push(sep);
                    buf.push_str(index);
                    if file_set.contains(buf.as_str()) {
                        return Some(buf);
                    }
                }
            }
            return None;
        }
    }

    // 2. Extensionless specifier — try appending each extension.
    for ext in TYPESCRIPT_EXTENSIONS {
        buf.truncate(base_len);
        buf.push_str(ext);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }

    // 3. Try index files inside the base as a directory.
    for index in INDEX_FILES {
        buf.truncate(base_len);
        buf.push(sep);
        buf.push_str(index);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }

    None
}

pub const SCRIPT_FILE_EXTENSIONS: &[&str] = &[".js", ".jsx", ".mjs", ".cjs", ".json"];

pub fn probe_script_files_with_set(base: &str, file_set: &FxHashSet<String>) -> Option<String> {
    if file_set.contains(base) {
        return Some(base.to_owned());
    }
    let mut buf = String::with_capacity(base.len() + 12);
    for extension in SCRIPT_FILE_EXTENSIONS {
        buf.clear();
        buf.push_str(base);
        buf.push_str(extension);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }
    for extension in SCRIPT_FILE_EXTENSIONS {
        buf.clear();
        buf.push_str(base);
        buf.push_str("/index");
        buf.push_str(extension);
        if file_set.contains(buf.as_str()) {
            return Some(buf);
        }
    }
    None
}

pub fn probe_script_files(base: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    if vfs.is_file(base) {
        return Some(base.to_path_buf());
    }
    let base_str = base.as_os_str().to_string_lossy();
    for extension in SCRIPT_FILE_EXTENSIONS {
        let candidate = PathBuf::from(format!("{base_str}{extension}"));
        if vfs.is_file(&candidate) {
            return Some(candidate);
        }
    }
    for extension in SCRIPT_FILE_EXTENSIONS {
        let candidate = base.join(format!("index{extension}"));
        if vfs.is_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Builds an [`ExtensionIndex`] from a pre-existing file set.
///
/// For each file in `file_set`, generates all specifier keys that would
/// resolve to it under TypeScript's probing rules, respecting priority:
/// `.ts` beats `.tsx` beats `.d.ts` for the same extensionless stem, and
/// extensionless stems beat directory-index stems for the same key.
///
/// The resulting map allows [`probe_extensions_with_index`] to resolve any
/// specifier with a single hash lookup instead of the 5 sequential probes
/// used by [`probe_extensions_with_set`].
///
/// # Performance
///
/// Pre-allocates the map at ~5 entries per file and merges priority tracking
/// into a single map (key -> (value, priority)) to halve hash lookups.
/// Key strings are built with direct push_str calls instead of format!() to
/// avoid format machinery allocations.
pub fn build_extension_index(file_set: &FxHashSet<String>) -> ExtensionIndex {
    // Single map stores (value, priority) together — one lookup per insert
    // instead of the two-map approach (priorities + index).
    // Pre-allocate at ~5 entries per file to avoid rehashing.
    let mut index: FxHashMap<String, (String, u8)> =
        FxHashMap::with_capacity_and_hasher(file_set.len() * 5, Default::default());

    // Helper closure: insert (key, value) only if priority improves.
    // Uses the entry API for a single hash lookup per call.
    let mut insert = |key: String, value: &str, priority: u8| match index.entry(key) {
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert((value.to_owned(), priority));
        }
        std::collections::hash_map::Entry::Occupied(mut e) => {
            if priority < e.get().1 {
                e.insert((value.to_owned(), priority));
            }
        }
    };

    for file in file_set {
        // Identity mapping: explicit TS extension -> itself (priority 0).
        if has_ts_extension(file) {
            insert(file.clone(), file, 0);
        }

        // Check each TS extension family for stem extraction.
        // .ts -> extensionless (priority 1), .js remap (priority 1)
        if let Some(stem) = file.strip_suffix(".ts") {
            // Guard: don't treat ".d.ts" as ".ts" here (handled below).
            if !stem.ends_with(".d") {
                insert(stem.to_owned(), file, 1);

                // stem + ".js" key
                let mut js_key = String::with_capacity(stem.len() + 3);
                js_key.push_str(stem);
                js_key.push_str(".js");
                insert(js_key, file, 1);

                // Directory-index stem: if filename is "index.ts", key is the parent dir.
                if let Some(dir) = stem.strip_suffix("/index") {
                    insert(dir.to_owned(), file, 4);
                    // JS index remap: "dir/index.js" -> "dir/index.ts"
                    let mut js_index_key = String::with_capacity(stem.len() + 3);
                    js_index_key.push_str(stem);
                    js_index_key.push_str(".js");
                    insert(js_index_key, file, 1);
                }
            }
        }

        // .tsx -> extensionless (priority 2), .js remap (priority 2), .jsx remap (priority 1)
        if let Some(stem) = file.strip_suffix(".tsx") {
            insert(stem.to_owned(), file, 2);

            // stem + ".js" key
            let mut js_key = String::with_capacity(stem.len() + 3);
            js_key.push_str(stem);
            js_key.push_str(".js");
            insert(js_key, file, 2);

            // stem + ".jsx" key
            let mut jsx_key = String::with_capacity(stem.len() + 4);
            jsx_key.push_str(stem);
            jsx_key.push_str(".jsx");
            insert(jsx_key, file, 1);

            // Directory-index stem: if filename is "index.tsx", key is the parent dir.
            if let Some(dir) = stem.strip_suffix("/index") {
                insert(dir.to_owned(), file, 5);

                let mut js_index_key = String::with_capacity(stem.len() + 3);
                js_index_key.push_str(stem);
                js_index_key.push_str(".js");
                insert(js_index_key, file, 2);
            }
        }

        // .d.ts -> extensionless (priority 3), .js remap (priority 3), .jsx remap (priority 2)
        if let Some(stem) = file.strip_suffix(".d.ts") {
            insert(stem.to_owned(), file, 3);

            // stem + ".js" key
            let mut js_key = String::with_capacity(stem.len() + 3);
            js_key.push_str(stem);
            js_key.push_str(".js");
            insert(js_key, file, 3);

            // stem + ".jsx" key
            let mut jsx_key = String::with_capacity(stem.len() + 4);
            jsx_key.push_str(stem);
            jsx_key.push_str(".jsx");
            insert(jsx_key, file, 2);
        }

        // .mts -> .mjs remap (priority 1)
        if let Some(stem) = file.strip_suffix(".mts") {
            if !stem.ends_with(".d") {
                let mut mjs_key = String::with_capacity(stem.len() + 4);
                mjs_key.push_str(stem);
                mjs_key.push_str(".mjs");
                insert(mjs_key, file, 1);
            }
        }

        // .d.mts -> .mjs remap (priority 2)
        if let Some(stem) = file.strip_suffix(".d.mts") {
            let mut mjs_key = String::with_capacity(stem.len() + 4);
            mjs_key.push_str(stem);
            mjs_key.push_str(".mjs");
            insert(mjs_key, file, 2);
        }

        // .cts -> .cjs remap (priority 1)
        if let Some(stem) = file.strip_suffix(".cts") {
            if !stem.ends_with(".d") {
                let mut cjs_key = String::with_capacity(stem.len() + 4);
                cjs_key.push_str(stem);
                cjs_key.push_str(".cjs");
                insert(cjs_key, file, 1);
            }
        }

        // .d.cts -> .cjs remap (priority 2)
        if let Some(stem) = file.strip_suffix(".d.cts") {
            let mut cjs_key = String::with_capacity(stem.len() + 4);
            cjs_key.push_str(stem);
            cjs_key.push_str(".cjs");
            insert(cjs_key, file, 2);
        }
    }

    // Strip priority values — the final ExtensionIndex only stores (key -> value).
    index.into_iter().map(|(k, (v, _))| (k, v)).collect()
}

/// Resolves a specifier via a single O(1) lookup in a pre-built [`ExtensionIndex`].
///
/// Returns the resolved path string if found, or `None` if no mapping exists.
/// The caller must ensure `base` is normalised (no `.` or `..` segments)
/// before calling, just as with [`probe_extensions_with_set`].
pub fn probe_extensions_with_index<'a>(base: &str, index: &'a ExtensionIndex) -> Option<&'a str> {
    index.get(base).map(String::as_str)
}

/// Like [`probe_extensions_with_index`] but accepts pre-split `dir` and
/// `specifier` parts, building the lookup key without an external allocation
/// when possible.
///
/// The caller must ensure neither `dir` nor `specifier` contains `.` or
/// `..` segments. When the specifier has `..`, normalise first and call
/// [`probe_extensions_with_index`] with the full normalised base instead.
pub fn probe_extensions_with_index_parts<'a>(
    dir: &str,
    specifier: &str,
    index: &'a ExtensionIndex,
) -> Option<&'a str> {
    let sep = '/';

    if dir.is_empty() {
        return index.get(specifier).map(String::as_str);
    }

    // Build the full key: "dir/specifier"
    let mut key = String::with_capacity(dir.len() + 1 + specifier.len());
    key.push_str(dir);
    key.push(sep);
    key.push_str(specifier);

    index.get(&key).map(String::as_str)
}

/// Returns `true` if `path` ends with a recognized TypeScript extension.
///
/// Used by [`probe_extensions`] to short-circuit probing when the import
/// specifier already includes an explicit `.ts`, `.tsx`, `.d.ts`, `.mts`,
/// `.cts`, `.d.mts`, or `.d.cts` extension.
fn has_ts_extension(path: &str) -> bool {
    TS_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use soll_core::vfs::MemoryFs;

    use super::probe_extensions;

    fn fs_with(paths: &[&str]) -> MemoryFs {
        let mut fs = MemoryFs::new();
        for &p in paths {
            fs.add_file(p, "");
        }
        fs
    }

    #[test]
    fn extensionless_resolves_to_ts_not_tsx_when_both_exist() {
        // When both `./foo.ts` and `./foo.tsx` exist, `.ts` must win (first in TYPESCRIPT_EXTENSIONS).
        let fs = fs_with(&["src/foo.ts", "src/foo.tsx"]);
        let result = probe_extensions(Path::new("src/foo"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/foo.ts")));
    }

    #[test]
    fn extensionless_resolves_tsx_when_only_tsx_exists() {
        let fs = fs_with(&["src/foo.tsx"]);
        let result = probe_extensions(Path::new("src/foo"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/foo.tsx")));
    }

    #[test]
    fn js_extension_remaps_to_ts() {
        let fs = fs_with(&["src/utils.ts"]);
        let result = probe_extensions(Path::new("src/utils.js"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/utils.ts")));
    }

    #[test]
    fn js_extension_remaps_to_tsx_when_ts_absent() {
        let fs = fs_with(&["src/comp.tsx"]);
        let result = probe_extensions(Path::new("src/comp.js"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/comp.tsx")));
    }

    #[test]
    fn mjs_extension_remaps_to_mts() {
        let fs = fs_with(&["src/mod.mts"]);
        let result = probe_extensions(Path::new("src/mod.mjs"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/mod.mts")));
    }

    #[test]
    fn explicit_ts_extension_returns_as_is() {
        let fs = fs_with(&["src/auth.ts"]);
        let result = probe_extensions(Path::new("src/auth.ts"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/auth.ts")));
    }

    #[test]
    fn explicit_ts_extension_missing_file_returns_none() {
        let fs = MemoryFs::new();
        let result = probe_extensions(Path::new("src/missing.ts"), &fs);
        assert_eq!(result, None);
    }

    #[test]
    fn index_file_resolution_for_directory() {
        let fs = fs_with(&["src/utils/index.ts"]);
        let result = probe_extensions(Path::new("src/utils"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/utils/index.ts")));
    }

    #[test]
    fn js_extension_index_fallback() {
        // import './utils/index.js' where actual file is utils/index.ts
        let fs = fs_with(&["src/utils/index.ts"]);
        let result = probe_extensions(Path::new("src/utils/index.js"), &fs);
        assert_eq!(result, Some(PathBuf::from("src/utils/index.ts")));
    }

    #[test]
    fn no_match_returns_none() {
        let fs = MemoryFs::new();
        let result = probe_extensions(Path::new("src/missing"), &fs);
        assert_eq!(result, None);
    }

    #[test]
    fn js_extension_no_ts_match_returns_none() {
        // Has a .js file but no .ts counterpart — must return None, not try extensionless probing.
        let fs = MemoryFs::new();
        let result = probe_extensions(Path::new("src/lib.js"), &fs);
        assert_eq!(result, None);
    }

    /// Kills `replace == with != in probe_extensions` on the `if js_ext == ".js"` guard.
    ///
    /// `.mjs` imports must NOT fall back to index file probing (only `.js` does).
    /// If the guard were inverted to `!= ".js"`, `.mjs` would incorrectly probe
    /// `INDEX_FILES` and resolve `src/mod/index.ts` here.
    #[test]
    fn mjs_extension_does_not_use_index_file_fallback() {
        // INDEX_FILES contains "index.ts" / "index.tsx".  Add one so the inverted
        // guard would incorrectly return Some, while the correct guard returns None.
        let fs = fs_with(&["src/mod/index.ts"]);
        let result = probe_extensions(Path::new("src/mod.mjs"), &fs);
        assert_eq!(result, None);
    }
}
