//! Batch fact collection over a set of file paths.
//!
//! [`collect_facts`] is the entry point for extracting facts from a list of
//! files in a single pass. It wraps [`crate::extract::extract_file_fact`],
//! iterning each path to a [`FileId`] and accumulating the results into a
//! [`FactsMap`]. Files that cannot be extracted (wrong language, missing from
//! the VFS, outside root) are silently skipped or produce diagnostics depending
//! on the failure mode — the same behaviour as the underlying extractor.
//!
//! # Design rationale
//!
//! Separating batch orchestration from single-file extraction keeps each layer
//! testable in isolation. The extractor owns "what to do with one file"; this
//! module owns "how to run the extractor across many files and collect results".

use std::path::{Path, PathBuf};

use filescope_core::ids::FileId;
use filescope_core::interner::InternerExt;
use filescope_core::{DiagnosticBag, Interner, Vfs};

use crate::extract::extract_file_fact;
use crate::types::FactsMap;

/// Collect facts for all files in the set.
///
/// Iterates `files`, interns each path to a [`FileId`], calls
/// [`extract_file_fact`], and inserts successful results into the returned
/// [`FactsMap`]. Files for which extraction returns `None` are skipped:
///
/// - Non-TypeScript-family files (JSON, TOML, …) are skipped silently.
/// - Files outside `root` are skipped silently.
/// - Files that cannot be read push an [`filescope_core::ErrorCode::IoError`]
///   diagnostic to `diagnostics` and are then skipped.
///
/// # Arguments
///
/// - `files` — absolute paths to all files that should be analyzed.
/// - `root` — project root; used to compute root-relative paths in each fact.
/// - `interner` — shared string interner; paths and specifiers are interned
///   into this table so identifiers remain stable across the pipeline.
/// - `vfs` — virtual filesystem used to read file contents.
/// - `diagnostics` — accumulator for non-fatal errors encountered during
///   extraction; callers should inspect this after the call.
///
/// # Returns
///
/// A [`FactsMap`] containing one entry per successfully extracted file.
pub fn collect_facts(
    files: &[PathBuf],
    root: &Path,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
) -> FactsMap {
    let mut map = FactsMap::new();

    for path in files {
        // Intern the absolute path to obtain a stable FileId for this file.
        // The FileId is used as the map key and is referenced throughout the
        // downstream pipeline to avoid repeated string comparisons.
        let file_id = FileId::new(interner.intern_path(path));

        // Delegate all per-file logic to extract_file_fact. It handles
        // classification, VFS reads, hashing, and parsing. We only decide
        // what to do with the result (insert or skip).
        if let Some(fact) = extract_file_fact(path, root, file_id, interner, vfs, diagnostics) {
            map.insert(fact);
        }
    }

    map
}
