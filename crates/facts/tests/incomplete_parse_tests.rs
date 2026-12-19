use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, OsFs};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::ContentHash;
use soll_git_index::{CacheValidator, GitIndex, IndexEntry, IndexStat};
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileFact, ResolvedManifest};
use tempfile::TempDir;

fn extract(path: &str, source: &str) -> (Vec<String>, Vec<String>) {
    let (imports, reports) = extract_with_locations(path, source);
    let reports = reports
        .into_iter()
        .map(|report| report.split_once(' ').expect("a location").1.to_string())
        .collect();
    (imports, reports)
}

fn extract_with_locations(path: &str, source: &str) -> (Vec<String>, Vec<String>) {
    let mut fs = MemoryFs::new();
    let absolute = format!("/project/{path}");
    fs.add_file(&absolute, source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let fact = extract_file_fact(
        Path::new(&absolute),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &FactCollectorRegistry::new(),
    )
    .expect("a fact");
    let imports = fact
        .parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(&interner).to_string())
        .collect();
    let reports = diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::IncompleteParse)
        .map(|diagnostic| {
            let location = diagnostic.location.map_or("-".to_string(), |location| {
                format!("{}:{}", location.line, location.column)
            });
            format!(
                "{location} {} {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                diagnostic.message
            )
        })
        .collect();
    (imports, reports)
}

#[test]
fn incomplete_parse_lost_import_of_a_scanned_specifier_is_recovered_and_reported() {
    let (imports, reports) = extract(
        "src/twice.ts",
        "import { a } from './x';\nif (a) /`/.test(a);\nimport { b } from './x';\n",
    );

    assert_eq!(imports, ["./x", "./x"]);
    assert_eq!(
        reports,
        [
            "src/twice.ts the import scanner did not read 1 module statement ('./x'); \
          the full parser recovered it"
        ]
    );
}

#[test]
fn incomplete_parse_lost_reexport_of_a_scanned_specifier_is_recovered_and_reported() {
    let (imports, reports) = extract(
        "src/twice.ts",
        "import { a } from './x';\nexport { c } from './y';\nif (a) /`/.test(a);\n\
         export { b } from './x';\nexport * from './y';\n",
    );

    assert_eq!(imports, ["./x", "./x", "./y"]);
    assert_eq!(
        reports,
        [
            "src/twice.ts the import scanner did not read 2 module statements ('./x', './y'); \
          the full parser recovered them"
        ]
    );
}

#[test]
fn incomplete_parse_report_in_a_source_with_a_hashbang_names_only_the_lost_statement() {
    let (imports, reports) = extract_with_locations(
        "src/cli.ts",
        "#!/usr/bin/env node\nimport { a } from './a';\nexport * from './c';\nif (a) /`/.test(a);\n\
         import { b } from './b';\n",
    );

    assert_eq!(imports, ["./a", "./b"]);
    assert_eq!(
        reports,
        [
            "5:1 src/cli.ts the import scanner did not read 1 module statement ('./b'); \
          the full parser recovered it"
        ]
    );
}

#[test]
fn incomplete_parse_import_lost_by_the_scanner_is_recovered_and_reported() {
    let (imports, reports) = extract(
        "src/lost.ts",
        "import { a } from './a';\nif (a) /`/.test(a);\nimport { b } from './b';\nexport * from './c';\n",
    );

    assert_eq!(imports, ["./a", "./b", "./c"]);
    assert_eq!(
        reports,
        [
            "src/lost.ts the import scanner did not read 2 module statements ('./b', './c'); \
          the full parser recovered them"
        ]
    );
}

#[test]
fn incomplete_parse_module_extension_source_is_checked_too() {
    let (imports, reports) = extract(
        "src/lost.mjs",
        "import { a } from './a.mjs';\nif (a) /`/.test(a);\nimport { b } from './b.mjs';\n",
    );

    assert_eq!(imports, ["./a.mjs", "./b.mjs"]);
    assert_eq!(reports.len(), 1, "{reports:?}");
}

#[test]
fn incomplete_parse_import_text_in_a_template_literal_is_not_an_import() {
    let (imports, reports) = extract(
        "src/sample.ts",
        "import { a } from './a';\nexport const sample = `\nimport { ghost } from './ghost';\n`;\n",
    );

    assert_eq!(imports, ["./a"]);
    assert_eq!(reports, Vec::<String>::new());
}

#[test]
fn incomplete_parse_source_that_the_full_parser_cannot_read_is_reported() {
    let (imports, reports) = extract(
        "src/broken.ts",
        "import { a } from './a';\nconst text = `open\nimport { b } from './b';\n",
    );

    assert_eq!(imports, ["./a"]);
    assert_eq!(
        reports,
        [
            "src/broken.ts the import scanner did not read all module statements, and the full \
          parser could not read the file to recover them"
        ]
    );
}

#[test]
fn incomplete_parse_complete_source_has_no_report() {
    let (imports, reports) = extract(
        "src/complete.ts",
        "import { a } from './a';\nconst re = /[\"'`]/;\nimport { b } from './b';\n",
    );

    assert_eq!(imports, ["./a", "./b"]);
    assert_eq!(reports, Vec::<String>::new());
}

#[derive(Default)]
struct MemoryBlobCache {
    blobs: Mutex<Vec<CachedFileFact>>,
}

impl BlobCache for MemoryBlobCache {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.blobs
            .lock()
            .unwrap()
            .iter()
            .find(|blob| &blob.content_hash == content_hash)
            .cloned()
    }

    fn put(&self, fact: &CachedFileFact) {
        self.blobs.lock().unwrap().push(fact.clone());
    }

    fn flush(&self) -> Result<(), String> {
        Ok(())
    }
}

struct Collection {
    reports: Vec<String>,
    tier_one_hits: u64,
}

fn project_with_file(path: &str, source: &str) -> TempDir {
    let project = tempfile::tempdir().expect("a temporary directory");
    let file = project.path().join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory"))
        .expect("the directory is created");
    std::fs::write(file, source).expect("the file is written");
    project
}

fn validator_of_unchanged_file(root: &Path, path: &str) -> CacheValidator {
    let metadata = std::fs::symlink_metadata(root.join(path)).expect("the file has metadata");
    let modified = metadata
        .modified()
        .expect("the file has a modification time")
        .duration_since(UNIX_EPOCH)
        .expect("the modification time is after the epoch");
    let oid = [0x11; 20];
    let index = GitIndex::from_entries(vec![IndexEntry {
        path: path.into(),
        oid,
        stat: IndexStat {
            mtime_sec: modified.as_secs() as u32,
            mtime_nsec: modified.subsec_nanos(),
            size: metadata.len() as u32,
        },
    }]);
    CacheValidator::new(&index, &HashMap::from([(path.to_owned(), oid)]))
}

fn collect(
    root: &Path,
    path: &str,
    blob_cache: &MemoryBlobCache,
    manifest: Option<&ResolvedManifest>,
) -> Collection {
    let registry = FactCollectorRegistry::new();
    let validator = manifest.map(|_| validator_of_unchanged_file(root, path));
    let ctx = CollectFactsContext {
        root,
        vfs: &OsFs,
        registry: &registry,
        cache_validator: validator.as_ref(),
        index_sizes: None,
        blob_cache: Some(blob_cache),
        resolved_manifest: manifest,
        source_hash: None,
    };
    let files = vec![root.join(path)];
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let (_facts, _profile, timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);
    let reports = diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::IncompleteParse)
        .map(|diagnostic| format!("{diagnostic:?}"))
        .collect();
    Collection {
        reports,
        tier_one_hits: timing.cache_tier1_hits,
    }
}

fn manifest_of(path: &str, source: &str) -> ResolvedManifest {
    ResolvedManifest {
        commit: [0u8; 20],
        entries: vec![(
            path.to_owned(),
            ContentHash::from_bytes(source.as_bytes()).0,
        )],
        collector_fingerprint: FactCollectorRegistry::new().fingerprint(),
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

fn assert_warm_run_repeats_the_report(path: &str, source: &str) {
    let project = project_with_file(path, source);
    let blob_cache = MemoryBlobCache::default();

    let cold = collect(project.path(), path, &blob_cache, None);
    assert_eq!(cold.reports.len(), 1, "{:?}", cold.reports);
    assert_eq!(cold.tier_one_hits, 0);

    let warm = collect(
        project.path(),
        path,
        &blob_cache,
        Some(&manifest_of(path, source)),
    );
    assert_eq!(warm.tier_one_hits, 1);
    assert_eq!(warm.reports, cold.reports);
}

#[test]
fn incomplete_parse_recovered_import_is_reported_on_a_warm_run() {
    assert_warm_run_repeats_the_report(
        "src/lost.ts",
        "import { a } from './a';\nif (a) /`/.test(a);\nimport { b } from './b';\nexport * from './c';\n",
    );
}

#[test]
fn incomplete_parse_unreadable_source_is_reported_on_a_warm_run() {
    assert_warm_run_repeats_the_report(
        "src/broken.ts",
        "import { a } from './a';\nconst text = `open\nimport { b } from './b';\n",
    );
}

#[test]
fn incomplete_parse_complete_source_has_no_report_on_a_warm_run() {
    let path = "src/complete.ts";
    let source = "import { a } from './a';\nimport { b } from './b';\n";
    let project = project_with_file(path, source);
    let blob_cache = MemoryBlobCache::default();
    collect(project.path(), path, &blob_cache, None);

    let warm = collect(
        project.path(),
        path,
        &blob_cache,
        Some(&manifest_of(path, source)),
    );

    assert_eq!(warm.tier_one_hits, 1);
    assert_eq!(warm.reports, Vec::<String>::new());
}
