//! Tests for JavaScript and TypeScript files above the legacy 100 KiB parse cutoff.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use soll_core::category::Language;
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, OsFs};
use soll_facts::collection::{collect_facts, CollectFactsContext, CollectFactsTiming};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};
use soll_facts::extract::extract_file_fact;
use soll_facts::types::{ContentHash, FileFact};
use soll_git_index::{CacheValidator, GitIndex, IndexEntry, IndexStat};
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage, ResolvedManifest};
use tempfile::TempDir;

const LEGACY_PARSE_LIMIT: usize = 100 * 1024;
const TYPESCRIPT_PARSE_LIMIT: usize = 2 * 1024 * 1024;
const SOURCE_SPECIFIER: &str = "../src/source";

fn source_importing_helper(exact_len: usize) -> String {
    let mut content = format!("import {{ value }} from '{SOURCE_SPECIFIER}';\n");
    let mut case = 0;
    loop {
        let line = format!("test('case {case}', () => {{ expect(value).toBe(1); }});\n");
        if content.len() + line.len() > exact_len {
            break;
        }
        content.push_str(&line);
        case += 1;
    }
    content.extend(std::iter::repeat_n(' ', exact_len - content.len()));
    content
}

fn extract(
    path: &str,
    content: &str,
    registry: &FactCollectorRegistry,
) -> (Option<FileFact>, Interner, DiagnosticBag) {
    let mut fs = MemoryFs::new();
    fs.add_file(path, content);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let fact = extract_file_fact(
        Path::new(path),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        registry,
    );
    (fact, interner, diagnostics)
}

fn import_specifiers(fact: &FileFact, interner: &Interner) -> Vec<String> {
    fact.parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(interner).to_owned())
        .collect()
}

fn has_oversized_diagnostic(diagnostics: &DiagnosticBag) -> bool {
    diagnostics
        .diagnostics()
        .iter()
        .any(|d| d.code == ErrorCode::OversizedFile)
}

#[test]
fn large_source_typescript_family_files_just_above_100_kib_keep_their_imports() {
    for extension in ["ts", "tsx", "js", "jsx"] {
        let path = format!("/project/test/big.test.{extension}");
        let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);

        let (fact, interner, diagnostics) = extract(&path, &content, &FactCollectorRegistry::new());

        let fact = fact.unwrap_or_else(|| panic!("expected a fact for {path}"));
        assert_eq!(
            import_specifiers(&fact, &interner),
            vec![SOURCE_SPECIFIER.to_owned()],
            "{path}: the import of the source file must survive"
        );
        assert!(
            !has_oversized_diagnostic(&diagnostics),
            "{path}: a file below the upper bound must not report OversizedFile"
        );
        assert_eq!(
            fact.content_hash,
            ContentHash::from_bytes(content.as_bytes()),
            "{path}: content hash must cover the whole file"
        );
    }
}

#[test]
fn large_source_typescript_file_at_the_upper_bound_is_parsed() {
    let content = source_importing_helper(TYPESCRIPT_PARSE_LIMIT);

    let (fact, interner, diagnostics) = extract(
        "/project/test/huge.test.ts",
        &content,
        &FactCollectorRegistry::new(),
    );

    let fact = fact.expect("expected a fact at the upper bound");
    assert_eq!(
        import_specifiers(&fact, &interner),
        vec![SOURCE_SPECIFIER.to_owned()]
    );
    assert!(!has_oversized_diagnostic(&diagnostics));
}

#[test]
fn large_source_typescript_file_above_the_upper_bound_is_a_leaf_with_a_diagnostic() {
    let content = source_importing_helper(TYPESCRIPT_PARSE_LIMIT + 1);

    let (fact, _interner, diagnostics) = extract(
        "/project/test/huge.test.ts",
        &content,
        &FactCollectorRegistry::new(),
    );

    let fact = fact.expect("a file above the bound stays in the graph as a leaf");
    assert!(fact.parsed.imports.is_empty());
    assert!(fact.parsed.exports.is_empty());
    assert_eq!(
        fact.content_hash,
        ContentHash::from_bytes(content.as_bytes())
    );
    assert!(
        has_oversized_diagnostic(&diagnostics),
        "the skipped parse must stay visible as a diagnostic"
    );
    let message = &diagnostics.diagnostics()[0].message;
    assert!(
        message.contains(&TYPESCRIPT_PARSE_LIMIT.to_string()),
        "diagnostic must name the applied bound, got: {message}"
    );
}

fn rust_source_of(len: usize) -> String {
    let mut content = String::from("use std::fmt;\n");
    while content.len() <= len {
        content.push_str("// filler line to grow the file past the limit\n");
    }
    content
}

#[test]
fn large_source_rust_file_above_100_kib_is_parsed() {
    let content = rust_source_of(LEGACY_PARSE_LIMIT + 1024);

    let (fact, _interner, diagnostics) = extract(
        "/project/src/big.rs",
        &content,
        &FactCollectorRegistry::new(),
    );

    let fact = fact.expect("expected a parsed fact");
    assert_eq!(fact.parsed.imports.len(), 1);
    assert!(!has_oversized_diagnostic(&diagnostics));
}

#[test]
fn large_source_rust_file_above_the_upper_bound_is_a_leaf_with_a_diagnostic() {
    let content = rust_source_of(TYPESCRIPT_PARSE_LIMIT + 1);

    let (fact, _interner, diagnostics) = extract(
        "/project/src/huge.rs",
        &content,
        &FactCollectorRegistry::new(),
    );

    let fact = fact.expect("expected a leaf fact");
    assert!(fact.parsed.imports.is_empty());
    assert!(has_oversized_diagnostic(&diagnostics));
}

#[derive(Debug)]
struct BundledOutputCollector {
    filter: FileFilter,
}

impl FactCollector for BundledOutputCollector {
    fn name(&self) -> &str {
        "BundledOutput"
    }

    fn languages(&self) -> &[Language] {
        &[]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn oversized_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.filter)
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        CollectorOutput::default()
    }
}

#[test]
fn large_source_bundled_output_that_a_collector_claims_keeps_the_legacy_cutoff() {
    let registry = FactCollectorRegistry::new().add(BundledOutputCollector {
        filter: FileFilter::Glob(vec!["dist/bundle.js".to_owned()]),
    });
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);

    let (fact, _interner, diagnostics) = extract("/project/dist/bundle.js", &content, &registry);

    let fact = fact.expect("expected a leaf fact");
    assert!(
        fact.parsed.imports.is_empty(),
        "claimed bundled output is not parsed above 100 KiB"
    );
    assert!(
        !has_oversized_diagnostic(&diagnostics),
        "the diagnostic stays suppressed for claimed bundled output"
    );
}

struct MockBlobCache {
    blobs: Mutex<Vec<CachedFileFact>>,
}

impl MockBlobCache {
    fn new() -> Self {
        Self {
            blobs: Mutex::new(Vec::new()),
        }
    }

    fn insert(&self, fact: CachedFileFact) {
        self.blobs.lock().unwrap().push(fact);
    }

    fn len(&self) -> usize {
        self.blobs.lock().unwrap().len()
    }
}

impl BlobCache for MockBlobCache {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.blobs
            .lock()
            .unwrap()
            .iter()
            .find(|f| &f.content_hash == content_hash)
            .cloned()
    }

    fn put(&self, fact: &CachedFileFact) {
        self.blobs.lock().unwrap().push(fact.clone());
    }

    fn flush(&self) -> Result<(), String> {
        Ok(())
    }
}

const BIG_TEST_PATH: &str = "test/big.test.ts";

fn project_with_big_test(content: &str) -> TempDir {
    let project = tempfile::tempdir().expect("a temporary directory");
    for (path, text) in [
        ("src/source.ts", "export const value = 1;\n"),
        (BIG_TEST_PATH, content),
    ] {
        let file = project.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory"))
            .expect("the directory is created");
        std::fs::write(file, text).expect("the file is written");
    }
    project
}

fn validator_of_unchanged_big_test(root: &Path) -> CacheValidator {
    let metadata =
        std::fs::symlink_metadata(root.join(BIG_TEST_PATH)).expect("the file has metadata");
    let modified = metadata
        .modified()
        .expect("the file has a modification time")
        .duration_since(UNIX_EPOCH)
        .expect("the modification time is after the epoch");
    let oid = [0x11; 20];
    let index = GitIndex::from_entries(vec![IndexEntry {
        path: BIG_TEST_PATH.into(),
        oid,
        stat: IndexStat {
            mtime_sec: modified.as_secs() as u32,
            mtime_nsec: modified.subsec_nanos(),
            size: metadata.len() as u32,
        },
    }]);
    CacheValidator::new(&index, &HashMap::from([(BIG_TEST_PATH.to_owned(), oid)]))
}

fn exact_manifest(content: &str, fingerprint: [u8; 8]) -> ResolvedManifest {
    ResolvedManifest {
        commit: [0u8; 20],
        entries: vec![(
            BIG_TEST_PATH.to_owned(),
            ContentHash::from_bytes(content.as_bytes()).0,
        )],
        collector_fingerprint: fingerprint,
        config_hash: 0,
        changed_since: None,
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    }
}

fn legacy_leaf_blob(content: &str, fingerprint: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: BIG_TEST_PATH.to_owned(),
        content_hash: ContentHash::from_bytes(content.as_bytes()).0,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: fingerprint,
    }
}

struct BigTestRun {
    specifiers: Vec<String>,
    timing: CollectFactsTiming,
    diagnostics: DiagnosticBag,
}

fn collect_big_test(
    project: &TempDir,
    registry: &FactCollectorRegistry,
    blob_cache: Option<&dyn BlobCache>,
    manifest: Option<&ResolvedManifest>,
) -> BigTestRun {
    let root = project.path();
    let validator = manifest.map(|_| validator_of_unchanged_big_test(root));
    let ctx = CollectFactsContext {
        root,
        vfs: &OsFs,
        registry,
        cache_validator: validator.as_ref(),
        index_sizes: None,
        blob_cache,
        resolved_manifest: manifest,
        source_hash: None,
    };
    let files: Vec<PathBuf> = vec![root.join(BIG_TEST_PATH)];
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let (map, _profile, timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);
    let fact = map.iter().next().expect("expected one fact").1;
    BigTestRun {
        specifiers: import_specifiers(fact, &interner),
        timing,
        diagnostics,
    }
}

#[test]
fn large_source_collect_facts_keeps_imports_and_collector_imports_of_a_large_test_file() {
    let mut content = String::from("jest.requireActual('../src/actual');\n");
    content.push_str(&source_importing_helper(LEGACY_PARSE_LIMIT + 1024));
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new().with_defaults();

    let specifiers = collect_big_test(&project, &registry, None, None).specifiers;

    assert!(
        specifiers.contains(&SOURCE_SPECIFIER.to_owned()),
        "static import missing: {specifiers:?}"
    );
    assert!(
        specifiers.contains(&"../src/actual".to_owned()),
        "jest.requireActual import missing: {specifiers:?}"
    );
}

#[test]
fn large_source_stale_leaf_fact_from_an_older_binary_is_not_served_from_tier_two() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let blob_cache = MockBlobCache::new();
    blob_cache.insert(legacy_leaf_blob(&content, registry.fingerprint()));

    let BigTestRun {
        specifiers, timing, ..
    } = collect_big_test(&project, &registry, Some(&blob_cache), None);

    assert_eq!(
        specifiers,
        vec![SOURCE_SPECIFIER.to_owned()],
        "stale leaf blob was served: tier1={} tier2={} misses={}",
        timing.cache_tier1_hits,
        timing.cache_tier2_hits,
        timing.cache_misses
    );
    assert_eq!(timing.cache_tier2_hits, 0);
}

#[test]
fn large_source_stale_leaf_fact_from_an_older_binary_is_not_served_from_tier_one() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let blob_cache = MockBlobCache::new();
    blob_cache.insert(legacy_leaf_blob(&content, registry.fingerprint()));
    let manifest = exact_manifest(&content, registry.fingerprint());

    let BigTestRun {
        specifiers, timing, ..
    } = collect_big_test(&project, &registry, Some(&blob_cache), Some(&manifest));

    assert_eq!(
        specifiers,
        vec![SOURCE_SPECIFIER.to_owned()],
        "stale leaf blob was served: tier1={} tier2={} misses={}",
        timing.cache_tier1_hits,
        timing.cache_tier2_hits,
        timing.cache_misses
    );
    assert_eq!(timing.cache_tier1_hits, 0);
}

#[test]
fn large_source_second_run_serves_imports_of_a_large_file_from_tier_one() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let blob_cache = MockBlobCache::new();

    let first = collect_big_test(&project, &registry, Some(&blob_cache), None);
    assert_eq!(first.specifiers, vec![SOURCE_SPECIFIER.to_owned()]);
    assert_eq!(first.timing.cache_misses, 1);
    assert_eq!(blob_cache.len(), 1);

    let manifest = exact_manifest(&content, registry.fingerprint());
    let second = collect_big_test(&project, &registry, Some(&blob_cache), Some(&manifest));

    assert_eq!(second.specifiers, vec![SOURCE_SPECIFIER.to_owned()]);
    assert_eq!(
        second.timing.cache_tier1_hits, 1,
        "tier2={} misses={}",
        second.timing.cache_tier2_hits, second.timing.cache_misses
    );
    assert_eq!(blob_cache.len(), 1, "a cache hit must not write a new blob");
}

#[test]
fn large_source_file_above_the_upper_bound_reports_oversized_on_a_warm_run() {
    let content = source_importing_helper(TYPESCRIPT_PARSE_LIMIT + 1);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let blob_cache = MockBlobCache::new();

    let cold = collect_big_test(&project, &registry, Some(&blob_cache), None);
    assert!(has_oversized_diagnostic(&cold.diagnostics));

    let manifest = exact_manifest(&content, registry.fingerprint());
    let warm = collect_big_test(&project, &registry, Some(&blob_cache), Some(&manifest));

    assert_eq!(warm.timing.cache_tier1_hits, 1);
    assert!(
        has_oversized_diagnostic(&warm.diagnostics),
        "a cached leaf fact must still report OversizedFile"
    );
}

#[test]
fn large_source_file_below_the_upper_bound_reports_nothing_on_a_warm_run() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let blob_cache = MockBlobCache::new();
    collect_big_test(&project, &registry, Some(&blob_cache), None);

    let manifest = exact_manifest(&content, registry.fingerprint());
    let warm = collect_big_test(&project, &registry, Some(&blob_cache), Some(&manifest));

    assert_eq!(warm.timing.cache_tier1_hits, 1);
    assert!(!has_oversized_diagnostic(&warm.diagnostics));
}

#[test]
fn large_source_claimed_bundled_output_reports_nothing_on_a_warm_run() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new().add(BundledOutputCollector {
        filter: FileFilter::Glob(vec![BIG_TEST_PATH.to_owned()]),
    });
    let blob_cache = MockBlobCache::new();
    let cold = collect_big_test(&project, &registry, Some(&blob_cache), None);
    assert!(cold.specifiers.is_empty());

    let manifest = exact_manifest(&content, registry.fingerprint());
    let warm = collect_big_test(&project, &registry, Some(&blob_cache), Some(&manifest));

    assert_eq!(warm.timing.cache_tier1_hits, 1);
    assert!(!has_oversized_diagnostic(&warm.diagnostics));
}

#[test]
fn large_source_index_size_does_not_skip_the_parse() {
    let content = source_importing_helper(LEGACY_PARSE_LIMIT + 1024);
    let project = project_with_big_test(&content);
    let registry = FactCollectorRegistry::new();
    let mut index_sizes = rustc_hash::FxHashMap::default();
    index_sizes.insert(BIG_TEST_PATH.to_owned(), (LEGACY_PARSE_LIMIT + 1024) as u32);
    let root = project.path();
    let ctx = CollectFactsContext {
        root,
        vfs: &OsFs,
        registry: &registry,
        cache_validator: None,
        index_sizes: Some(&index_sizes),
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let files: Vec<PathBuf> = vec![root.join(BIG_TEST_PATH)];
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let (map, _profile, _timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    let fact = map.iter().next().expect("expected one fact").1;
    assert_eq!(
        import_specifiers(fact, &interner),
        vec![SOURCE_SPECIFIER.to_owned()]
    );
}
