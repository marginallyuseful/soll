//! Extension probing for TypeScript module resolution.
//!
//! Given a bare specifier like `./utils`, tries candidate extensions
//! (`.ts`, `.tsx`, `.d.ts`, `/index.ts`, `/index.tsx`) until a file is
//! found on disk. Implements the probing order defined by TypeScript's
//! `bundler` module resolution.

use std::path::{Path, PathBuf};

/// File extensions tried when resolving a TypeScript import without an
/// explicit extension. Ordered by priority — `.ts` is tried first.
pub const TYPESCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".d.ts"];

/// Index file names tried when the base path is a directory.
/// Checked after extension probing fails.
pub const INDEX_FILES: &[&str] = &["index.ts", "index.tsx"];

/// Probes the filesystem for a TypeScript file matching `base`.
///
/// Tries, in order:
/// 1. `base.ts`, `base.tsx`, `base.d.ts`
/// 2. `base/index.ts`, `base/index.tsx`
///
/// Returns the first path that exists on disk, or `None` if no match is found.
pub fn probe_extensions(base: &Path) -> Option<PathBuf> {
    let base_str = base.as_os_str().to_string_lossy();

    // Try appending each extension to the base path.
    for ext in TYPESCRIPT_EXTENSIONS {
        let candidate = PathBuf::from(format!("{}{}", base_str, ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // Try index files inside the base path as a directory.
    for index in INDEX_FILES {
        let candidate = base.join(index);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}
