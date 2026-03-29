//! Extension probing for TypeScript module resolution.
//!
//! Given a bare specifier like `./utils`, tries candidate extensions
//! (`.ts`, `.tsx`, `.d.ts`, `/index.ts`, `/index.tsx`) until a file is
//! found on disk. Also handles JS→TS extension remapping for modern
//! ESM-style TypeScript projects that use `.js` extensions in import
//! specifiers. Implements the probing order defined by TypeScript's
//! `bundler` module resolution.

use std::path::{Path, PathBuf};

/// File extensions tried when resolving a TypeScript import without an
/// explicit extension. Ordered by priority — `.ts` is tried first.
pub const TYPESCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".d.ts"];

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
/// 1. If `base` has a JS-family extension (`.js`, `.jsx`, `.mjs`, `.cjs`),
///    strip it and probe TS counterparts (e.g. `.js` → `.ts`, `.tsx`, `.d.ts`).
///    For `.js`, also tries index files in the stripped stem as a directory.
///    Returns `None` immediately if no TS match is found (does not fall through).
/// 2. Otherwise (extensionless specifier): `base.ts`, `base.tsx`, `base.d.ts`
/// 3. `base/index.ts`, `base/index.tsx`
///
/// Returns the first path that exists on disk, or `None` if no match is found.
pub fn probe_extensions(base: &Path) -> Option<PathBuf> {
    let base_str = base.as_os_str().to_string_lossy();

    // 1. Check if base has a JS-family extension that needs remapping.
    for &(js_ext, ts_exts) in JS_REMAP {
        if let Some(stem) = base_str.strip_suffix(js_ext) {
            for ts_ext in ts_exts {
                let candidate = PathBuf::from(format!("{}{}", stem, ts_ext));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            // Also try index files for .js (e.g. import "./utils/index.js")
            if js_ext == ".js" {
                let stem_path = Path::new(stem);
                for index in INDEX_FILES {
                    let candidate = stem_path.join(index);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
            // Had a JS ext but no TS match found — don't fall through to
            // extensionless probing (that would incorrectly try foo.js.ts).
            return None;
        }
    }

    // 2. Extensionless specifier — try appending each extension to the base path.
    for ext in TYPESCRIPT_EXTENSIONS {
        let candidate = PathBuf::from(format!("{}{}", base_str, ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // 3. Try index files inside the base path as a directory.
    for index in INDEX_FILES {
        let candidate = base.join(index);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}
