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

use filescope_core::vfs::Vfs;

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
/// Candidates are built in a reusable [`String`] buffer using
/// [`std::path::MAIN_SEPARATOR`] for directory joins, ensuring they match
/// the OS-native separator convention used in the set.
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

    let sep = std::path::MAIN_SEPARATOR;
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
    let sep = std::path::MAIN_SEPARATOR;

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

    use filescope_core::vfs::MemoryFs;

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
