//! Batch fact collection over a set of file paths.
//!
//! [`collect_facts`] is the entry point for extracting facts from a list of
//! files in a single pass. It wraps [`crate::extract::extract_file_fact`],
//! interning each path to a [`FileId`] and accumulating the results into a
//! [`FactsMap`]. Files that cannot be extracted (wrong language, missing from
//! the VFS, outside root) are silently skipped or produce diagnostics depending
//! on the failure mode — the same behaviour as the underlying extractor.
//!
//! # Design rationale
//!
//! Separating batch orchestration from single-file extraction keeps each layer
//! testable in isolation. The extractor owns "what to do with one file"; this
//! module owns "how to run the extractor across many files and collect results".
//!
//! # Parallelism strategy
//!
//! Extraction is embarrassingly parallel: each file is independent. We use
//! rayon to parse files concurrently. Each rayon task creates a local
//! [`Interner`] for the parser (which requires `&mut Interner`), then remaps
//! all [`InternId`] values into a shared [`ConcurrentInterner`] while still
//! inside the rayon task. After `par_iter` completes, the `ConcurrentInterner`
//! is converted to a sequential `Interner` via [`into_interner`](soll_core::ConcurrentInterner::into_interner).
//! Cache hits call [`crate::cache_convert::from_cached_concurrent`] inside the
//! rayon task, so all interning — parsed and cached alike — happens in parallel.
//! The merge phase only collects pre-remapped facts; no per-fact interning is
//! required.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::ids::{FileId, ModuleSpecifier, SymbolId};
use soll_core::interner::InternId;
use soll_core::path::RootRelativePath;
use soll_core::{ConcurrentInterner, DiagnosticBag, FileCategory, Interner, Vfs};
use soll_git_index::CacheValidator;
use soll_parser::types::{
    ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile,
};
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileFact, ResolvedManifest};

use crate::cache_convert::{from_cached_concurrent, to_cached};
use crate::custom::jest_config::extract_preset_file_fact;
use crate::custom::non_literal::report_non_literal_specifiers;
use crate::custom::registry::FactCollectorRegistry;
use crate::extract::{
    extract_file_fact, is_non_utf8_python_fact, report_non_utf8_file, report_oversized_file,
};
use crate::incomplete_parse::report_incomplete_parse;
use crate::types::{FactsMap, FileFact};

/// Shared immutable context for a single [`collect_facts`] invocation.
///
/// Groups the read-only parameters that are threaded unchanged through the
/// extraction pipeline, keeping the function signature manageable.
pub struct CollectFactsContext<'a> {
    /// Workspace root — used to compute root-relative paths for cache keys.
    pub root: &'a Path,
    /// Virtual filesystem for reading source file contents.
    pub vfs: &'a dyn Vfs,
    /// Registry of custom fact collectors to run after parsing.
    pub registry: &'a FactCollectorRegistry,
    /// Git index-based cache validator for tier-1 eligibility.
    ///
    /// When present, files whose index OID and filesystem stat match are
    /// eligible for path-only cache lookups (no VFS read, no hashing).
    pub cache_validator: Option<&'a CacheValidator>,
    /// Git index file sizes for tracked files, keyed by root-relative path.
    ///
    /// When present, used to skip oversized files without a `stat` syscall.
    /// Falls back to `vfs.file_size()` for files not in this map.
    pub index_sizes: Option<&'a rustc_hash::FxHashMap<String, u32>>,
    /// New git-aware blob cache for content-addressed lookups.
    ///
    /// When present, enables a parallel cache path that uses the resolved
    /// manifest for tier-1 lookups and content-hash blobs for tier-2 lookups.
    /// This path is checked before the legacy `FactsCache` path because manifest
    /// lookups are O(1) HashMap hits — faster than stat+read.
    pub blob_cache: Option<&'a dyn BlobCache>,
    /// Resolved manifest with entries and changed_since for tier decisions.
    ///
    /// Provides the mapping from root-relative paths to content hashes and the
    /// set of files changed since the manifest's commit. Used together with
    /// `blob_cache` to avoid parsing unchanged files.
    pub resolved_manifest: Option<&'a ResolvedManifest>,
    /// Compile-time source hash of the soll binary (`SOLL_SOURCE_HASH`).
    ///
    /// When present, mixed into the cache fingerprint so that parser or
    /// collector code changes invalidate cached facts even when file
    /// content is unchanged.
    pub source_hash: Option<&'a str>,
}

/// Payload produced by the parallel extraction phase for a single file.
///
/// Both cache hits and cache misses produce a `Parsed` payload — cache hits
/// call [`crate::cache_convert::from_cached_concurrent`] inside the rayon task
/// so all interning happens in parallel. The merge phase never needs to intern:
///
/// - **`Parsed`** — the file was parsed or served from cache with `InternId`s
///   already remapped into the shared `ConcurrentInterner`'s ID space during
///   the parallel phase.
/// - **`Empty`** — extraction produced no fact (unsupported language, outside root,
///   etc.).
pub(crate) enum ExtractPayload {
    /// Parsed or cache-hit fact already remapped to shared interner ID space.
    Parsed(FileFact),
    /// No fact produced (unsupported file, outside root, I/O error, etc.).
    Empty,
}

/// Per-file parse timing entry for profiling output.
///
/// Captures the wall-clock duration for extracting facts from a single file,
/// including I/O, hashing, and oxc parsing. Only files above the p95
/// threshold are surfaced in the CLI output to keep the envelope compact.
#[derive(Debug, Clone)]
pub struct FileParseTime {
    /// Root-relative path of the parsed file.
    pub path: String,
    /// Wall-clock duration in microseconds for fact extraction of this file.
    pub duration_us: u64,
}

/// Sub-phase timing breakdown returned by [`collect_facts`].
///
/// Separates the parallel parse phase (rayon worker tasks) from the sequential
/// merge phase (re-interning + id remapping) so callers can identify which
/// sub-phase dominates the facts collection cost. Also includes per-tier
/// cache statistics when a `FactsCache` is provided.
#[derive(Debug, Clone)]
pub struct CollectFactsTiming {
    /// Wall-clock time spent in the parallel parse phase (rayon par_iter) in milliseconds.
    pub parse_parallel_ms: u64,
    /// Wall-clock time spent in the sequential merge phase (interner remapping) in milliseconds.
    pub merge_sequential_ms: u64,
    /// Number of files served from the path-only tier-1 cache (git-unchanged).
    pub cache_tier1_hits: u64,
    /// Number of files served from the content-addressed tier-2 cache.
    pub cache_tier2_hits: u64,
    /// Number of files that required a full parse (cache miss).
    pub cache_misses: u64,
    /// Cumulative microseconds spent reading from the cache across all threads.
    pub cache_read_us: u64,
    /// Cumulative microseconds spent writing to the cache in the merge phase.
    pub cache_write_us: u64,
}

/// Aggregate parse timing collected during [`collect_facts`].
///
/// Carries per-file timing for files above the p95 threshold, plus summary
/// statistics so callers can surface performance data in the CLI output
/// without post-processing the full timing vector.
#[derive(Debug, Clone, Default)]
pub struct ParseTimingProfile {
    /// Per-file timings for files whose duration exceeds the p95 threshold,
    /// sorted descending by duration.
    pub outliers: Vec<FileParseTime>,
    /// Number of files successfully extracted (parsed).
    pub file_count: u64,
    /// p50 (median) parse duration in microseconds.
    pub p50_us: u64,
    /// p95 parse duration in microseconds.
    pub p95_us: u64,
}

/// Collect facts for all files in the set, optionally using a cache.
///
/// Iterates `files`, interns each path to a [`FileId`], calls
/// [`extract_file_fact`], and inserts successful results into the returned
/// [`FactsMap`]. Files for which extraction returns `None` are skipped:
///
/// - Non-TypeScript-family files (JSON, TOML, …) are skipped silently.
/// - Files outside `root` are skipped silently.
/// - Files that cannot be read push an [`soll_core::ErrorCode::IoError`]
///   diagnostic to `diagnostics` and are then skipped.
///
/// When `cache` is provided, a three-tier lookup strategy avoids redundant
/// parsing:
///
/// - **Tier 1**: if the file passes `cache_validator.is_unchanged()`, look up
///   by path alone (no VFS read, no hashing).
/// - **Tier 2**: read the file and compute its content hash, then look up
///   by path + hash (skips parsing on a match).
/// - **Tier 3 (miss)**: full extraction via [`extract_file_fact`], then
///   write the result to the cache in the merge phase.
///
/// # Arguments
///
/// - `files` — absolute paths to all files that should be analyzed.
/// - `interner` — shared string interner; paths and specifiers are interned
///   into this table so identifiers remain stable across the pipeline.
/// - `diagnostics` — accumulator for non-fatal errors encountered during
///   extraction; callers should inspect this after the call.
/// - `ctx` — shared immutable context (root, vfs, registry, cache,
///   cache_validator) — see [`CollectFactsContext`].
///
/// # Returns
///
/// A tuple of:
/// - [`FactsMap`] — one entry per successfully extracted file.
/// - [`ParseTimingProfile`] — p50/p95 percentiles and per-file outliers.
/// - [`CollectFactsTiming`] — wall-clock sub-phase breakdown (parse vs merge)
///   plus per-tier cache hit/miss counts and timing.
pub fn collect_facts(
    files: &[PathBuf],
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
    ctx: &CollectFactsContext<'_>,
    base_interner: Option<Interner>,
) -> (FactsMap, ParseTimingProfile, CollectFactsTiming) {
    let root_prefix = format!("{}/", ctx.root.display());
    let collector_fp = effective_fingerprint(&ctx.registry.fingerprint(), ctx.source_hash);
    let blob_fp = blob_fingerprint(&collector_fp);

    // Build lookup structures from the resolved manifest (if available).
    //
    // `manifest_entries` maps root-relative path → content_hash for O(1) lookups.
    // `changed_set` is `None` for exact-hit manifests (tier-1 eligible for all files)
    // or `Some(set)` listing files that changed since the manifest commit.
    let manifest_entries: Option<FxHashMap<&str, [u8; 8]>> =
        ctx.resolved_manifest.as_ref().map(|m| {
            m.entries
                .iter()
                .map(|(path, hash)| (path.as_str(), *hash))
                .collect()
        });
    let changed_set: Option<Option<FxHashSet<&str>>> = ctx.resolved_manifest.as_ref().map(|m| {
        m.changed_since
            .as_ref()
            .map(|paths| paths.iter().map(|p| p.as_str()).collect())
    });
    // Also check the manifest's collector fingerprint matches the active set.
    // If it doesn't, the blob cache is stale and we skip the new path entirely.
    let blob_cache_active = ctx.blob_cache.is_some()
        && manifest_entries.is_some()
        && ctx
            .resolved_manifest
            .as_ref()
            .is_some_and(|m| m.collector_fingerprint == collector_fp);

    // Phase 1: parallel extraction — each file gets its own local Interner and
    // DiagnosticBag so there is no sharing or locking between rayon threads.
    // A shared `ConcurrentInterner` receives all interned strings from every
    // rayon task via lock-free concurrent insertion. Each task remaps its local
    // `InternId`s into the concurrent interner's ID space before returning, so
    // the merge phase never needs to re-intern parsed facts.
    //
    // Cache hits call `from_cached_concurrent` inside each rayon task, so they
    // arrive pre-remapped just like parsed facts. The result tuple always
    // carries either `ExtractPayload::Parsed` (remapped) or `::Empty`.
    type ExtractResult = (
        ExtractPayload,
        DiagnosticBag,
        Option<(String, u128)>,
        Option<CachedFileFact>,
        u64,
        u64,
        u64,
        u64,
    );
    /// Chunk size for directory-sorted rayon dispatch.
    ///
    /// Files from the git index are lexicographically sorted, so files in the
    /// same directory are adjacent. Chunking preserves this locality — each
    /// rayon task processes files from the same directory, maximizing kernel
    /// dentry cache hits and reducing path resolution overhead.
    const IO_CHUNK_SIZE: usize = 64;

    let concurrent = match base_interner {
        Some(base) => ConcurrentInterner::from_interner(base),
        None => ConcurrentInterner::new(),
    };
    let parse_start = Instant::now();
    let results: Vec<ExtractResult> = files
        .par_chunks(IO_CHUNK_SIZE)
        .flat_map_iter(|chunk| {
            chunk.iter().map(|path| {
                let mut local_interner = Interner::new();
                let mut local_diagnostics = DiagnosticBag::new();

                // Per-file cache tracking.
                let mut tier1_hits: u64 = 0;
                let mut tier2_hits: u64 = 0;
                let mut misses: u64 = 0;
                let mut cache_read_us: u64 = 0;
                let mut cached_for_write: Option<CachedFileFact> = None;

                // Compute root-relative path for cache key lookups.
                let rel_path = RootRelativePath::from_absolute(path, ctx.root);

                // Note: a previous pre-flight optimisation short-circuited here by
                // returning `ExtractPayload::Empty` for files that the git index
                // reported as oversized. That optimisation has been removed because
                // oversized files are now included as leaf nodes with a content hash
                // for change detection. The normal extraction path handles them by
                // reading the file, computing the hash, and returning a minimal
                // `FileFact` with empty imports — see `extract_file_fact`.

                // --- Blob-cache tier 1: manifest-based path-only lookup ---
                // When the blob cache is active and the file is NOT in the
                // changed set (or the manifest is an exact hit), look up the
                // content hash from the manifest and retrieve the blob.
                if let (true, Some(ref rp), Some(bc), Some(ref entries)) = (
                    blob_cache_active,
                    &rel_path,
                    ctx.blob_cache,
                    &manifest_entries,
                ) {
                    let path_fp = path_fingerprint(&blob_fp, rp);
                    // Determine whether this file is eligible for tier-1:
                    // - exact hit (changed_set outer Option is Some, inner is None) → all files eligible
                    // - ancestor hit → eligible only if the file is NOT in changed_set
                    let tier1_eligible = match &changed_set {
                        Some(None) => true, // exact hit
                        Some(Some(set)) => !set.contains(rp.as_str()),
                        None => false, // no manifest
                    };
                    let unchanged = ctx
                        .cache_validator
                        .is_some_and(|v| v.is_unchanged(path, ctx.root));
                    if tier1_eligible && unchanged {
                        if let Some(content_hash) = entries.get(rp.as_str()) {
                            let read_start = Instant::now();
                            let cached = bc.get(content_hash);
                            cache_read_us += read_start.elapsed().as_micros() as u64;

                            if let Some(mut cached) =
                                cached.filter(|c| c.collector_fingerprint == path_fp)
                            {
                                // Override path — blob store is content-addressed,
                                // so the stored path is meaningless.
                                cached.path = rp.as_str().to_owned();
                                tier1_hits = 1;
                                let fact = from_cached_concurrent(&cached, &concurrent);
                                report_skipped_parse(&fact, path, ctx, &mut local_diagnostics);
                                report_incomplete_parse(
                                    &fact.annotations,
                                    fact.path.as_str(),
                                    &mut local_diagnostics,
                                );
                                report_non_literal_specifiers(
                                    &fact.annotations,
                                    fact.path.as_str(),
                                    &mut local_diagnostics,
                                );
                                return (
                                    ExtractPayload::Parsed(fact),
                                    local_diagnostics,
                                    None,
                                    None,
                                    tier1_hits,
                                    tier2_hits,
                                    misses,
                                    cache_read_us,
                                );
                            }
                        }
                    }
                }

                // Normal extraction path — read file, hash, possibly check tier 2.
                // Use root-relative path for FileId interning so that fresh-parsed
                // and cached FileIds are identical (both use root-relative strings).
                let file_id = match &rel_path {
                    Some(rp) => FileId::from_root_relative(rp, &mut local_interner),
                    None => {
                        // Path is not under root — skip this file silently.
                        return (
                            ExtractPayload::Empty,
                            local_diagnostics,
                            None,
                            None,
                            tier1_hits,
                            tier2_hits,
                            misses,
                            cache_read_us,
                        );
                    }
                };
                let file_start = Instant::now();
                let fact = extract_file_fact(
                    path,
                    ctx.root,
                    file_id,
                    &mut local_interner,
                    ctx.vfs,
                    &mut local_diagnostics,
                    ctx.registry,
                );
                let timing = fact.as_ref().map(|_| {
                    let elapsed_us = file_start.elapsed().as_micros();
                    let rel = path
                        .to_string_lossy()
                        .strip_prefix(&root_prefix)
                        .unwrap_or(&path.to_string_lossy())
                        .to_string();
                    (rel, elapsed_us)
                });

                // --- Blob-cache tier 2: content-addressed lookup after parsing ---
                // File was in the changed set (or not in manifest), so we parsed
                // it. Now check the blob cache by content hash.
                if let (Some(ref fact), Some(ref rp), Some(bc)) = (&fact, &rel_path, ctx.blob_cache)
                {
                    let path_fp = path_fingerprint(&blob_fp, rp);
                    let read_start = Instant::now();
                    let cached = bc.get(&fact.content_hash.0);
                    cache_read_us += read_start.elapsed().as_micros() as u64;

                    if let Some(mut cached) = cached.filter(|c| c.collector_fingerprint == path_fp)
                    {
                        // Override path — blob store is content-addressed.
                        cached.path = rp.as_str().to_owned();
                        tier2_hits = 1;
                        let fact = from_cached_concurrent(&cached, &concurrent);
                        return (
                            ExtractPayload::Parsed(fact),
                            local_diagnostics,
                            timing,
                            None,
                            tier1_hits,
                            tier2_hits,
                            misses,
                            cache_read_us,
                        );
                    }
                }

                // --- Tier 3: cache miss — schedule write if cache is active ---
                // `to_cached` must run BEFORE the remap because it resolves InternIds
                // via the local interner. After remap the local IDs are invalidated.
                // Buffer for blob cache when available.
                let needs_cache_write = ctx.blob_cache.is_some();
                if let (Some(ref fact), true) = (&fact, needs_cache_write) {
                    let path_fp = path_fingerprint(&blob_fp, &fact.path);
                    let cf = to_cached(fact, &local_interner, &path_fp);
                    cached_for_write = Some(cf);
                    misses = 1;
                }

                // Remap InternIds from local interner space into the shared
                // ConcurrentInterner space, still inside the rayon task. This
                // eliminates the sequential merge-phase interning cost.
                let payload = match fact {
                    Some(mut fact) => {
                        let remap_table = build_remap_table(&local_interner, &concurrent);
                        remap_fact_via_table(&mut fact, &remap_table);
                        ExtractPayload::Parsed(fact)
                    }
                    None => ExtractPayload::Empty,
                };

                (
                    payload,
                    local_diagnostics,
                    timing,
                    cached_for_write,
                    tier1_hits,
                    tier2_hits,
                    misses,
                    cache_read_us,
                )
            })
        })
        .collect();
    let parse_parallel_ms = parse_start.elapsed().as_millis() as u64;

    // Convert the concurrent interner into a sequential interner for downstream
    // phases. All parsed facts already reference IDs in this interner's space.
    *interner = concurrent.into_interner();

    // Phase 2: sequential merge — collect pre-remapped facts (all interning was
    // done in the parallel phase) and write cache misses to the cache backend.
    let merge_start = Instant::now();
    let mut map = FactsMap::new();
    let mut timings: Vec<(String, u128)> = Vec::new();
    let mut total_tier1: u64 = 0;
    let mut total_tier2: u64 = 0;
    let mut total_misses: u64 = 0;
    let mut total_read_us: u64 = 0;
    let mut total_write_us: u64 = 0;

    for (payload, local_diags, timing, cached_for_write, t1, t2, m, read_us) in results {
        // Merge diagnostics from this file's local bag into the shared bag.
        diagnostics.extend(local_diags);
        total_tier1 += t1;
        total_tier2 += t2;
        total_misses += m;
        total_read_us += read_us;

        match payload {
            ExtractPayload::Parsed(fact) => {
                // Already remapped to shared interner space during par_iter.
                // Cache hits are also interned in the parallel phase via
                // `from_cached_concurrent`, so all payloads arrive pre-remapped.
                map.insert(fact);
            }
            ExtractPayload::Empty => {}
        }
        if let Some(t) = timing {
            timings.push(t);
        }
        // Write cache misses to blob cache.
        if let Some(ref cf) = cached_for_write {
            if let Some(bc) = ctx.blob_cache {
                let write_start = Instant::now();
                bc.put(cf);
                total_write_us += write_start.elapsed().as_micros() as u64;
            }
        }
    }
    // Flush buffered blob cache writes to the store.
    if let Some(bc) = ctx.blob_cache {
        let flush_start = Instant::now();
        if let Err(e) = bc.flush() {
            diagnostics.push(soll_core::Diagnostic::new(
                soll_core::ErrorCode::IoError,
                format!("blob cache flush failed: {e}"),
            ));
        }
        total_write_us += flush_start.elapsed().as_micros() as u64;
    }
    let merge_sequential_ms = merge_start.elapsed().as_millis() as u64;

    let profile = build_timing_profile(&timings);
    let sub_timing = CollectFactsTiming {
        parse_parallel_ms,
        merge_sequential_ms,
        cache_tier1_hits: total_tier1,
        cache_tier2_hits: total_tier2,
        cache_misses: total_misses,
        cache_read_us: total_read_us,
        cache_write_us: total_write_us,
    };
    (map, profile, sub_timing)
}

/// Bump when extraction or resolution yields a different result for unchanged content.
///
/// Blobs are keyed by content hash, and a manifest has the resolutions and the
/// graph of its commit. The source hash that protects them is absent when
/// `source-versioned = false`, so the blob fingerprint, the manifest config
/// hash and the graph invalidation key include this version.
pub const FACTS_EXTRACTION_VERSION: u32 = 23;

/// Mixes [`FACTS_EXTRACTION_VERSION`] into the fingerprint stored with each blob.
fn blob_fingerprint(collector_fp: &[u8; 8]) -> [u8; 8] {
    let mut input = [0u8; 12];
    input[..8].copy_from_slice(collector_fp);
    input[8..].copy_from_slice(&FACTS_EXTRACTION_VERSION.to_le_bytes());
    xxhash_rust::xxh3::xxh3_64(&input).to_le_bytes()
}

/// Mixes the root-relative path into the blob fingerprint.
///
/// The facts of a file depend on its name and folder, so a blob that another path
/// wrote under the same content hash is a miss.
fn path_fingerprint(blob_fp: &[u8; 8], path: &RootRelativePath) -> [u8; 8] {
    let mut input = Vec::with_capacity(8 + path.as_str().len());
    input.extend_from_slice(blob_fp);
    input.extend_from_slice(path.as_str().as_bytes());
    xxhash_rust::xxh3::xxh3_64(&input).to_le_bytes()
}

/// Reports a cached leaf fact whose file is above its parse limit or not valid UTF-8, as a fresh extraction does.
fn report_skipped_parse(
    fact: &FileFact,
    path: &Path,
    ctx: &CollectFactsContext<'_>,
    diagnostics: &mut DiagnosticBag,
) {
    let FileCategory::Source(language) = fact.category else {
        return;
    };
    if !fact.parsed.imports.is_empty() || !fact.parsed.exports.is_empty() {
        return;
    }
    if let Ok(size) = ctx.vfs.file_size(path) {
        report_oversized_file(language, &fact.path, size, ctx.registry, diagnostics);
        if is_non_utf8_python_fact(fact, size, ctx.registry) {
            report_non_utf8_file(&fact.path, diagnostics);
        }
    }
}

/// Computes the effective cache fingerprint by mixing the collector fingerprint
/// with an optional source hash.
///
/// When `source_hash` is `Some`, the source hash bytes are appended to the
/// collector fingerprint and re-hashed, producing a fingerprint that changes
/// whenever either the collector set or the soll binary changes. When `None`,
/// the collector fingerprint is returned as-is.
pub fn effective_fingerprint(collector_fp: &[u8; 8], source_hash: Option<&str>) -> [u8; 8] {
    match source_hash {
        Some(hash) => {
            let mut input = Vec::with_capacity(8 + hash.len());
            input.extend_from_slice(collector_fp);
            input.extend_from_slice(hash.as_bytes());
            xxhash_rust::xxh3::xxh3_64(&input).to_le_bytes()
        }
        None => *collector_fp,
    }
}

/// The candidate file extensions tried when a preset specifier has no extension.
///
/// Jest preset specifiers are often written without an extension (e.g. `"./my-preset"`).
/// We probe these extensions in order — TypeScript variants first because most modern
/// presets are written in TS — and return the first file that the VFS can stat.
const PRESET_PROBE_EXTENSIONS: &[&str] = &["ts", "js", "mjs", "cjs", "tsx", "jsx"];

/// Maximum number of discovery iterations to prevent runaway depth in transitive chains.
///
/// Each iteration may discover new preset files that themselves reference further presets.
/// Discovers and extracts preset config files referenced by jest_config annotations.
///
/// After the first extraction pass (`collect_facts`), some entries in `facts` may
/// carry a `"jest_config"` annotation with a `Preset` file reference pointing to a
/// relative path (e.g. `"./my-preset"`). If that file was not included in the
/// initial file set it will be absent from `facts`.
///
/// This function fills that gap by:
///
/// 1. Scanning `facts` for files whose `"jest_config"` annotation contains a
///    [`soll_jest_config::ConfigFileRef`] with
///    [`soll_jest_config::ConfigOption::Preset`] and a specifier that starts with
///    `./` or `../`.
/// 2. Resolving each such specifier relative to the config file's parent directory
///    and normalising the result to a root-relative path.  When the specifier has
///    no file extension, the function probes the extensions listed in
///    [`PRESET_PROBE_EXTENSIONS`] in order.
/// 3. If the resolved file exists in the VFS but does **not** yet have a
///    `"jest_config"` annotation in `facts`, it calls [`extract_preset_file_fact`] on it
///    and inserts the result into `facts`.
/// 4. Repeats steps 1–3 until no new preset files are discovered in a pass.
///    A seen-set prevents re-visiting the same (config, specifier) pair, so
///    cyclic preset chains terminate without a depth limit.
///
/// Bare package specifiers (e.g. `"ts-jest"`, `"@my-org/jest-preset"`) are
/// intentionally skipped — they require topology access available only in the
/// reducer, not during fact extraction.
///
/// # Arguments
///
/// - `facts` — the facts map produced by `collect_facts`; modified in-place.
/// - `interner` — the interner from the same `collect_facts` call; used to intern
///   new file paths and create `FileId` values.
/// - `vfs` — virtual filesystem used to probe for preset files.
/// - `root` — workspace root for computing root-relative paths.
/// - `registry` — fact collector registry; the same one used during `collect_facts`
///   so that `JestConfigCollector` also runs on the newly discovered preset files,
///   which are not named `jest.config.*`.
/// - `diagnostics` — accumulator for non-fatal errors; a missing or unreadable
///   preset file pushes a diagnostic here.
pub fn discover_preset_configs(
    facts: &mut FactsMap,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    root: &Path,
    registry: &FactCollectorRegistry,
    diagnostics: &mut DiagnosticBag,
) {
    // Tracks (config_path, specifier) pairs already processed to detect cycles
    // and avoid redundant work across iterations.
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();

    loop {
        // Collect (config_file_root_relative_path, preset_specifier) pairs from the
        // current facts map. We snapshot the candidate list before mutating `facts`
        // to avoid borrowing issues during insertion.
        let candidates: Vec<(String, String)> = facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let config: soll_jest_config::JestConfig = fact
                    .annotations
                    .get(&crate::custom::jest_config::JEST_CONFIG)?;
                let path_str = fact.path.as_str().to_owned();
                let preset_specifiers: Vec<String> = config
                    .file_refs
                    .into_iter()
                    .filter(|r| {
                        matches!(r.option, soll_jest_config::ConfigOption::Preset)
                            && (r.specifier.starts_with("./") || r.specifier.starts_with("../"))
                    })
                    .map(|r| r.specifier)
                    .collect();
                if preset_specifiers.is_empty() {
                    None
                } else {
                    Some(
                        preset_specifiers
                            .into_iter()
                            .map(move |s| (path_str.clone(), s)),
                    )
                }
            })
            .flatten()
            .filter(|pair| !seen.contains(pair))
            .collect();

        if candidates.is_empty() {
            break;
        }

        let mut discovered_any = false;
        for (config_path_str, specifier) in candidates {
            seen.insert((config_path_str.clone(), specifier.clone()));

            // Resolve the specifier relative to the config file's parent directory.
            // `config_path_str` is root-relative (e.g. `packages/app/jest.config.ts`).
            // We join it with `root` to get the absolute parent dir, apply the
            // specifier, then normalise dots and make the result root-relative again.
            let config_abs = root.join(&config_path_str);
            let config_parent = match config_abs.parent() {
                Some(p) => p,
                None => continue,
            };
            let joined = config_parent.join(&specifier);
            let normalised = soll_core::path::normalize_path(&joined);

            // Probe for the concrete file on disk, trying the specifier as-is first
            // (may already have an extension) and then appending each candidate
            // extension in order.
            let resolved_abs = probe_preset_path(&normalised, vfs);

            let abs_path = match resolved_abs {
                Some(p) => p,
                None => continue, // File not found — skip silently.
            };

            // Convert the absolute path to a root-relative path. Skip if outside root.
            let rel_path = match RootRelativePath::from_absolute(&abs_path, root) {
                Some(r) => r,
                None => continue,
            };

            // Intern the path and build the FileId so we can check the facts map.
            let file_id = FileId::from_root_relative(&rel_path, interner);

            if facts.get(file_id).is_some_and(|fact| {
                fact.annotations
                    .has(&crate::custom::jest_config::JEST_CONFIG)
            }) {
                continue;
            }

            // Extract facts for the preset file and insert into the map.
            if let Some(fact) = extract_preset_file_fact(
                &abs_path,
                root,
                file_id,
                interner,
                vfs,
                diagnostics,
                registry,
            ) {
                facts.insert(fact);
                discovered_any = true;
            }
        }

        if !discovered_any {
            break;
        }
    }
}

/// Probes for a preset file on the VFS, trying the path as-is then with each
/// extension in [`PRESET_PROBE_EXTENSIONS`].
///
/// Returns the first `PathBuf` whose size can be successfully queried via `vfs`,
/// or `None` if no candidate exists. This avoids touching the real filesystem
/// and works correctly with `MemoryFs` in tests.
fn probe_preset_path(base: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    // Try the path verbatim first — the specifier may already carry an extension.
    if vfs.file_size(base).is_ok() {
        return Some(base.to_path_buf());
    }
    // Try appending each candidate extension in order.
    for ext in PRESET_PROBE_EXTENSIONS {
        let mut candidate = base.to_path_buf();
        let stem = base.file_name()?;
        let mut name = stem.to_os_string();
        name.push(".");
        name.push(ext);
        candidate.set_file_name(name);
        if vfs.file_size(&candidate).is_ok() {
            return Some(candidate);
        }
    }
    None
}

/// Computes the [`ParseTimingProfile`] from raw per-file timings.
///
/// Extracts p50/p95 percentiles and collects entries above p95 as outliers,
/// sorted descending by duration. Outliers are only reported when the
/// distribution has meaningful spread (coefficient of variation > 1, i.e.
/// stddev > mean). When parse times are uniformly tight, the outlier list
/// would just be noise. Returns a zero-valued profile when the input is empty.
fn build_timing_profile(timings: &[(String, u128)]) -> ParseTimingProfile {
    if timings.is_empty() {
        return ParseTimingProfile {
            outliers: Vec::new(),
            file_count: 0,
            p50_us: 0,
            p95_us: 0,
        };
    }

    let mut sorted: Vec<u128> = timings.iter().map(|(_, t)| *t).collect();
    sorted.sort_unstable();

    let p50 = sorted[sorted.len() / 2];
    let p95_idx = ((sorted.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
    let p95 = sorted[p95_idx.min(sorted.len() - 1)];

    // Only report outliers when the distribution has meaningful spread.
    // Compute coefficient of variation (stddev / mean). When CV <= 1 the
    // parse times are relatively uniform and outliers are just noise.
    let n = sorted.len() as f64;
    let mean = sorted.iter().map(|&t| t as f64).sum::<f64>() / n;
    let variance = sorted
        .iter()
        .map(|&t| (t as f64 - mean).powi(2))
        .sum::<f64>()
        / n;
    let stddev = variance.sqrt();

    let outliers = if mean > 0.0 && stddev > mean {
        let mut v: Vec<FileParseTime> = timings
            .iter()
            .filter(|(_, t)| *t > p95)
            .map(|(path, t)| FileParseTime {
                path: path.clone(),
                duration_us: *t as u64,
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.duration_us));
        v.truncate(10);
        v
    } else {
        Vec::new()
    };

    ParseTimingProfile {
        outliers,
        file_count: timings.len() as u64,
        p50_us: p50 as u64,
        p95_us: p95 as u64,
    }
}

// ---------------------------------------------------------------------------
// Table-based remap helpers
// ---------------------------------------------------------------------------

/// Builds a remap table that maps each local [`InternId`] to its corresponding
/// ID in the shared [`ConcurrentInterner`].
///
/// Iterates every string in `local` (indexed by `InternId`) and interns it into
/// the concurrent interner. The returned `Vec` is indexed by the local
/// `InternId::0` value; `table[local_id.0 as usize]` yields the shared ID.
///
/// This runs inside a rayon task, so the concurrent interner handles
/// deduplication across threads via lock-free shard access.
fn build_remap_table(local: &Interner, concurrent: &ConcurrentInterner) -> Vec<InternId> {
    let len = local.len();
    let mut table = Vec::with_capacity(len);
    for idx in 0..len {
        let local_id = InternId(idx as u32);
        let s = local.resolve(local_id);
        table.push(concurrent.intern(s));
    }
    table
}

/// Translates a local [`InternId`] to the shared ID space via a pre-built remap table.
///
/// The table must have been produced by [`build_remap_table`] for the same local
/// interner. Panics (in debug) if `local_id` is out of bounds.
#[inline]
fn table_remap_id(local_id: InternId, table: &[InternId]) -> InternId {
    table[local_id.0 as usize]
}

/// Translates a [`FileId`] via the remap table.
#[inline]
fn table_remap_file_id(id: FileId, table: &[InternId]) -> FileId {
    FileId::new(table_remap_id(id.0, table))
}

/// Translates a [`SymbolId`] via the remap table.
#[inline]
fn table_remap_symbol_id(id: SymbolId, table: &[InternId]) -> SymbolId {
    SymbolId::new(table_remap_id(id.0, table))
}

/// Translates a [`ModuleSpecifier`] via the remap table.
#[inline]
fn table_remap_module_specifier(spec: ModuleSpecifier, table: &[InternId]) -> ModuleSpecifier {
    ModuleSpecifier::new(table_remap_id(spec.0, table))
}

/// Remaps an [`ImportedName`] via the remap table.
fn table_remap_imported_name(name: &mut ImportedName, table: &[InternId]) {
    name.local = table_remap_symbol_id(name.local, table);
    name.imported = table_remap_symbol_id(name.imported, table);
}

/// Remaps an [`ExportedName`] via the remap table.
fn table_remap_exported_name(name: &mut ExportedName, table: &[InternId]) {
    name.local = table_remap_symbol_id(name.local, table);
    name.exported = table_remap_symbol_id(name.exported, table);
}

/// Remaps an [`ImportRecord`] in-place via the remap table.
fn table_remap_import_record(rec: &mut ImportRecord, table: &[InternId]) {
    rec.specifier = table_remap_module_specifier(rec.specifier, table);
    for name in &mut rec.names {
        table_remap_imported_name(name, table);
    }
    if let Some(ref mut s) = rec.default {
        *s = table_remap_symbol_id(*s, table);
    }
    if let Some(ref mut s) = rec.namespace {
        *s = table_remap_symbol_id(*s, table);
    }
}

/// Remaps an [`ExportRecord`] in-place via the remap table.
fn table_remap_export_record(rec: &mut ExportRecord, table: &[InternId]) {
    rec.kind = match rec.kind {
        ExportKind::Named => ExportKind::Named,
        ExportKind::Default => ExportKind::Default,
        ExportKind::ReExportNamed { source } => ExportKind::ReExportNamed {
            source: table_remap_module_specifier(source, table),
        },
        ExportKind::ReExportWildcard { source } => ExportKind::ReExportWildcard {
            source: table_remap_module_specifier(source, table),
        },
        ExportKind::ReExportNamespace { source, namespace } => ExportKind::ReExportNamespace {
            source: table_remap_module_specifier(source, table),
            namespace: table_remap_symbol_id(namespace, table),
        },
    };
    for name in &mut rec.names {
        table_remap_exported_name(name, table);
    }
}

/// Remaps a [`ParsedFile`] in-place, translating all [`InternId`]-based fields
/// via a pre-built remap table.
fn table_remap_parsed_file(parsed: &mut ParsedFile, table: &[InternId]) {
    parsed.file_id = table_remap_file_id(parsed.file_id, table);
    for rec in &mut parsed.imports {
        table_remap_import_record(rec, table);
    }
    for rec in &mut parsed.exports {
        table_remap_export_record(rec, table);
    }
}

/// Remaps every [`InternId`]-containing field in a [`FileFact`] from a local
/// interner's ID space into the shared concurrent interner's ID space, using a
/// pre-built remap table.
///
/// This is called inside each rayon task after parsing, so the remap happens in
/// parallel rather than sequentially in the merge phase. The `table` must have
/// been produced by [`build_remap_table`] for the same local interner that
/// created the IDs in `fact`.
fn remap_fact_via_table(fact: &mut FileFact, table: &[InternId]) {
    fact.file_id = table_remap_file_id(fact.file_id, table);
    table_remap_parsed_file(&mut fact.parsed, table);
    // Ensure consistency between the top-level file_id and parsed.file_id.
    fact.parsed.file_id = fact.file_id;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_timing_profile_empty_input() {
        let profile = build_timing_profile(&[]);
        assert_eq!(profile.file_count, 0);
        assert_eq!(profile.p50_us, 0);
        assert_eq!(profile.p95_us, 0);
        assert!(profile.outliers.is_empty());
    }

    #[test]
    fn build_timing_profile_uniform_distribution_suppresses_outliers() {
        // All files take the same time — CV = 0, so no outliers.
        let timings: Vec<(String, u128)> =
            (0..100).map(|i| (format!("file_{}.ts", i), 500)).collect();
        let profile = build_timing_profile(&timings);
        assert_eq!(profile.file_count, 100);
        assert!(
            profile.outliers.is_empty(),
            "uniform distribution should suppress outliers"
        );
    }

    #[test]
    fn build_timing_profile_skewed_distribution_reports_outliers() {
        // 95 files at 100µs, 5 files at 10_000µs — high CV, so outliers should appear.
        let mut timings: Vec<(String, u128)> =
            (0..95).map(|i| (format!("fast_{}.ts", i), 100)).collect();
        for i in 0..5 {
            timings.push((format!("slow_{}.ts", i), 10_000));
        }
        let profile = build_timing_profile(&timings);
        assert_eq!(profile.file_count, 100);
        assert!(
            !profile.outliers.is_empty(),
            "skewed distribution should report outliers"
        );
        // All outliers should be the slow files.
        for outlier in &profile.outliers {
            assert!(outlier.path.starts_with("slow_"));
        }
    }

    #[test]
    fn build_timing_profile_low_spread_suppresses_outliers() {
        // Slight variation but CV < 1 — should suppress.
        let timings: Vec<(String, u128)> = (0..100)
            .map(|i| (format!("file_{}.ts", i), 500 + (i % 10)))
            .collect();
        let profile = build_timing_profile(&timings);
        assert!(
            profile.outliers.is_empty(),
            "low-spread distribution should suppress outliers"
        );
    }
}
