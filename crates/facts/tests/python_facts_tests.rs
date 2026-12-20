//! Facts for Python files: imports, parser annotations and the report of unbounded sites.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::{FileCategory, Language};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, OsFs};
use soll_facts::cache_convert::{from_cached, to_cached};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::{ContentHash, FileFact};
use soll_git_index::{CacheValidator, GitIndex, IndexEntry, IndexStat};
use soll_parser::python::{
    PythonPathAnchor, PYTHON_PATH_REFS, PYTHON_SITES, PYTHON_STRING_TARGETS,
};
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileFact, ResolvedManifest};
use tempfile::TempDir;

const ROOT: &str = "/project";
const OVERSIZED: AnnotationKey<bool> = AnnotationKey::new("python.oversized", TypeTag::Bool);
const LEGACY_PARSE_LIMIT: usize = 100 * 1024;
const LARGE_PARSE_LIMIT: usize = 2 * 1024 * 1024;

const COMPUTED_IMPORT: &str =
    "import importlib\nimport os\n\nimportlib.import_module(os.environ[\"X\"])\n";
const COMPUTED_IMPORT_REPORT: &str = "pkg/loader.py:4:1 cannot resolve \
     'importlib.import_module(os.environ[\"X\"])' from 'pkg/loader.py': \
     the specifier is not a string literal";
const UNRESOLVED_READ: &str = "import os\n\ndata = open(os.environ[\"DATA\"]).read()\n";

struct Extraction {
    fact: FileFact,
    interner: Interner,
    diagnostics: DiagnosticBag,
}

impl Extraction {
    fn import_specifiers(&self) -> Vec<&str> {
        self.fact
            .parsed
            .imports
            .iter()
            .map(|import| import.specifier.resolve(&self.interner))
            .collect()
    }

    fn non_literal_calls(&self) -> Vec<String> {
        self.fact
            .annotations
            .get(&NON_LITERAL_IMPORTS)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.call)
            .collect()
    }
}

fn extract(path: &str, source: &str) -> Extraction {
    let absolute = format!("{ROOT}/{path}");
    let mut fs = MemoryFs::new();
    fs.add_file(&absolute, source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let fact = extract_file_fact(
        Path::new(&absolute),
        Path::new(ROOT),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &FactCollectorRegistry::new().with_defaults(),
    )
    .expect("a Python file gets a fact");
    Extraction {
        fact,
        interner,
        diagnostics,
    }
}

fn reports(diagnostics: &DiagnosticBag, code: ErrorCode) -> Vec<String> {
    diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .map(|diagnostic| {
            let location = diagnostic.location.expect("a location");
            format!(
                "{}:{}:{} {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                location.line,
                location.column,
                diagnostic.message
            )
        })
        .collect()
}

fn python_source_of(size: usize) -> String {
    let mut source = String::from("import b\n");
    while source.len() < size {
        source.push_str("x = 1\n");
    }
    source
}

#[test]
fn python_file_gets_fact() {
    let extraction = extract("a.py", "import b\n");

    assert_eq!(extraction.import_specifiers(), ["b"]);
    assert_eq!(
        extraction.fact.category,
        FileCategory::Source(Language::Python)
    );
}

#[test]
fn python_fact_keeps_parser_annotations() {
    let extraction = extract(
        "tests/test_a.py",
        "from unittest import mock\n\ndef test_f():\n    with mock.patch(\"a.b.f\"):\n        pass\n",
    );

    let targets: Vec<String> = extraction
        .fact
        .annotations
        .get(&PYTHON_STRING_TARGETS)
        .expect("the fact has the string targets")
        .into_iter()
        .map(|target| target.target)
        .collect();
    assert_eq!(targets, ["a.b.f"]);
}

#[test]
fn python_annotations_survive_cache_round_trip() {
    let extraction = extract("pkg/loader.py", COMPUTED_IMPORT);
    let sites = extraction.fact.annotations.get(&PYTHON_SITES);

    let cached = to_cached(&extraction.fact, &extraction.interner, &[0; 8]);
    let restored = from_cached(&cached, &mut Interner::new());

    assert_eq!(sites.as_ref().map(Vec::len), Some(1));
    assert_eq!(restored.annotations.get(&PYTHON_SITES), sites);
}

#[test]
fn python_class4_site_is_non_literal_import() {
    let extraction = extract("pkg/loader.py", COMPUTED_IMPORT);

    assert_eq!(
        extraction.non_literal_calls(),
        ["importlib.import_module(os.environ[\"X\"])"]
    );
    assert_eq!(
        reports(&extraction.diagnostics, ErrorCode::UnresolvedImport),
        [COMPUTED_IMPORT_REPORT]
    );
}

#[test]
fn python_class1_2_3_sites_are_not_non_literal() {
    let extraction = extract(
        "pkg/loader.py",
        "import importlib\n\ndef load(name):\n    importlib.import_module(f\"plugins.{name}\")\n    importlib.import_module(name)\n    exec(name)\n",
    );

    let sites = extraction.fact.annotations.get(&PYTHON_SITES);
    assert_eq!(sites.map(|sites| sites.len()), Some(3));
    assert!(extraction.non_literal_calls().is_empty());
    assert!(reports(&extraction.diagnostics, ErrorCode::UnresolvedImport).is_empty());
}

#[test]
fn python_unresolved_read_is_non_literal_only_in_a_test_module() {
    let production = extract("pkg/loader.py", UNRESOLVED_READ);
    assert_eq!(
        production
            .fact
            .annotations
            .get(&PYTHON_SITES)
            .map(|sites| sites.len()),
        Some(1)
    );
    assert!(production.non_literal_calls().is_empty());

    for test_module in [
        "tests/conftest.py",
        "tests/test_loader.py",
        "tests/loader_test.py",
    ] {
        let extraction = extract(test_module, UNRESOLVED_READ);
        assert_eq!(
            extraction.non_literal_calls(),
            ["open(os.environ[\"DATA\"])"],
            "{test_module}"
        );
    }
}

#[test]
fn python_site_text_over_several_lines_is_one_line_in_the_report() {
    let extraction = extract(
        "pkg/loader.py",
        "import importlib\nimport os\n\nimportlib.import_module(\n    os.environ[\"X\"],\n)\n",
    );

    assert_eq!(
        extraction.non_literal_calls(),
        ["importlib.import_module( os.environ[\"X\"], )"]
    );
}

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
    unresolved: Vec<String>,
    tier_one_hits: u64,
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
    registry: &FactCollectorRegistry,
    blob_cache: &MemoryBlobCache,
    manifest: Option<&ResolvedManifest>,
) -> Collection {
    let validator = manifest.map(|_| validator_of_unchanged_file(root, path));
    let ctx = CollectFactsContext {
        root,
        vfs: &OsFs,
        registry,
        cache_validator: validator.as_ref(),
        index_sizes: None,
        blob_cache: Some(blob_cache),
        resolved_manifest: manifest,
        source_hash: None,
    };
    let files = vec![root.join(path)];
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let (facts, _profile, timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);
    assert_eq!(facts.len(), 1, "one fact for {path}");
    Collection {
        unresolved: reports(&diagnostics, ErrorCode::UnresolvedImport),
        tier_one_hits: timing.cache_tier1_hits,
    }
}

#[test]
fn python_report_same_on_warm_cache() {
    let path = "pkg/loader.py";
    let project = TempDir::new().expect("a temporary directory");
    let file = project.path().join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory"))
        .expect("the directory is created");
    std::fs::write(file, COMPUTED_IMPORT).expect("the file is written");
    let registry = FactCollectorRegistry::new().with_defaults();
    let blob_cache = MemoryBlobCache {
        blobs: Mutex::new(Vec::new()),
    };

    let cold = collect(project.path(), path, &registry, &blob_cache, None);
    let manifest = ResolvedManifest {
        commit: [0u8; 20],
        entries: vec![(
            path.to_owned(),
            ContentHash::from_bytes(COMPUTED_IMPORT.as_bytes()).0,
        )],
        collector_fingerprint: registry.fingerprint(),
        config_hash: 0,
        changed_since: None,
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    let warm = collect(
        project.path(),
        path,
        &registry,
        &blob_cache,
        Some(&manifest),
    );

    assert_eq!(cold.unresolved, [COMPUTED_IMPORT_REPORT]);
    assert_eq!(cold.tier_one_hits, 0);
    assert_eq!(warm.unresolved, cold.unresolved);
    assert_eq!(warm.tier_one_hits, 1);
}

#[test]
fn oversized_python_file_is_tainted() {
    let extraction = extract("pkg/big.py", &python_source_of(3 * 1024 * 1024));

    assert!(extraction.import_specifiers().is_empty());
    assert_eq!(extraction.fact.annotations.get(&OVERSIZED), Some(true));
    assert_eq!(
        extraction
            .diagnostics
            .diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.code == ErrorCode::OversizedFile)
            .count(),
        1
    );
}

#[test]
fn python_file_between_the_two_parse_limits_is_parsed() {
    let source = python_source_of(LEGACY_PARSE_LIMIT + 1024);
    assert!(source.len() < LARGE_PARSE_LIMIT);

    let extraction = extract("pkg/medium.py", &source);

    assert_eq!(extraction.import_specifiers(), ["b"]);
    assert_eq!(extraction.fact.annotations.get(&OVERSIZED), None);
    assert!(extraction.diagnostics.diagnostics().is_empty());
}

const DOCSTRING_EXAMPLES: &str = "import os\n\n\ndef twice(value):\n    \"\"\"Doubles a value.\n\n    >>> from calc.ops import add\n    >>> if add(1, 1):\n    ...     import calc.extra\n    >>> import broken)\n    >>> add(2, 2)\n    4\n    \"\"\"\n    return value * 2\n";
const TEXT_EXAMPLES: &str = "Usage\n=====\n\n>>> from calc.ops import add\n>>> add(1, 1)\n2\n";

fn try_extract(path: &str, source: &str) -> Option<FileFact> {
    let absolute = format!("{ROOT}/{path}");
    let mut fs = MemoryFs::new();
    fs.add_file(&absolute, source);
    let mut interner = Interner::new();
    let file_id = FileId::new(interner.intern(path));
    extract_file_fact(
        Path::new(&absolute),
        Path::new(ROOT),
        file_id,
        &mut interner,
        &fs,
        &mut DiagnosticBag::new(),
        &FactCollectorRegistry::new().with_defaults(),
    )
}

#[test]
fn doctest_example_imports_join_the_imports_of_the_python_file() {
    let extraction = extract("pkg/helpers.py", DOCSTRING_EXAMPLES);

    assert_eq!(
        extraction.import_specifiers(),
        ["os", "calc.ops", "calc.extra"]
    );
    assert!(extraction.diagnostics.is_empty());
}

#[test]
fn doctest_text_file_gets_a_python_fact_with_the_example_imports() {
    for path in ["tests/test_notes.txt", "docs/usage.rst", "docs/guide.md"] {
        let extraction = extract(path, TEXT_EXAMPLES);

        assert_eq!(extraction.import_specifiers(), ["calc.ops"], "{path}");
        assert_eq!(
            extraction.fact.category,
            FileCategory::Source(Language::Python),
            "{path}"
        );
    }
}

#[test]
fn text_file_without_a_doctest_import_gets_no_fact() {
    assert!(try_extract("docs/notes.txt", "Notes.\n").is_none());
    assert!(try_extract("docs/sum.rst", ">>> 1 + 1\n2\n").is_none());
    assert!(try_extract("data/values.csv", TEXT_EXAMPLES).is_none());
}

const DOCTEST_READ: &str = "def version():\n    \"\"\"Returns the version.\n\n    >>> open(\"data/v.txt\").read().strip()\n    '1.0'\n    \"\"\"\n";
const DOCTEST_COMPUTED_IMPORT: &str = "def load():\n    \"\"\"Loads a module.\n\n    >>> import importlib, os\n    >>> importlib.import_module(os.environ[\"M\"])\n    \"\"\"\n";
const DOCTEST_COMPUTED_IMPORT_REPORT: &str = "pkg/dyn.py:5:9 cannot resolve \
     'importlib.import_module(os.environ[\"M\"])' from 'pkg/dyn.py': \
     the specifier is not a string literal";

#[test]
fn doctest_example_path_ref_joins_the_path_refs_of_the_python_file() {
    let extraction = extract("pkg/version.py", DOCTEST_READ);

    let references = extraction
        .fact
        .annotations
        .get(&PYTHON_PATH_REFS)
        .unwrap_or_default();
    let found: Vec<(&PythonPathAnchor, &str)> = references
        .iter()
        .map(|reference| (&reference.anchor, reference.path.as_str()))
        .collect();
    assert_eq!(found, [(&PythonPathAnchor::Cwd, "data/v.txt")]);
}

#[test]
fn doctest_example_class4_site_is_non_literal_import_with_a_report() {
    let extraction = extract("pkg/dyn.py", DOCTEST_COMPUTED_IMPORT);

    assert_eq!(
        extraction.non_literal_calls(),
        ["importlib.import_module(os.environ[\"M\"])"]
    );
    assert_eq!(
        reports(&extraction.diagnostics, ErrorCode::UnresolvedImport),
        [DOCTEST_COMPUTED_IMPORT_REPORT]
    );
}

const TEXT_READ: &str = "Version\n=======\n\n>>> open(\"data/v.txt\").read().strip()\n'1.0'\n";
const TEXT_COMPUTED_IMPORT: &str =
    "Loader\n======\n\n>>> import importlib, os\n>>> importlib.import_module(os.environ[\"M\"])\n";
const TEXT_COMPUTED_IMPORT_REPORT: &str = "docs/dyn.rst:5:5 cannot resolve \
     'importlib.import_module(os.environ[\"M\"])' from 'docs/dyn.rst': \
     the specifier is not a string literal";

#[test]
fn doctest_text_example_path_ref_gives_the_file_a_fact_with_the_path_ref() {
    for path in ["tests/test_notes.txt", "docs/usage.rst", "docs/guide.md"] {
        let extraction = extract(path, TEXT_READ);

        let references = extraction
            .fact
            .annotations
            .get(&PYTHON_PATH_REFS)
            .unwrap_or_default();
        let found: Vec<(&PythonPathAnchor, &str)> = references
            .iter()
            .map(|reference| (&reference.anchor, reference.path.as_str()))
            .collect();
        assert_eq!(found, [(&PythonPathAnchor::Cwd, "data/v.txt")], "{path}");
        assert!(extraction.import_specifiers().is_empty(), "{path}");
    }
}

#[test]
fn doctest_text_example_class4_site_is_non_literal_import_with_a_report() {
    let extraction = extract("docs/dyn.rst", TEXT_COMPUTED_IMPORT);

    assert_eq!(
        extraction.non_literal_calls(),
        ["importlib.import_module(os.environ[\"M\"])"]
    );
    assert_eq!(
        reports(&extraction.diagnostics, ErrorCode::UnresolvedImport),
        [TEXT_COMPUTED_IMPORT_REPORT]
    );
}

const TEXT_UNRESOLVED_READ: &str =
    "Reader\n======\n\n>>> import os\n>>> open(os.environ[\"F\"]).read()\n";
const TEXT_UNRESOLVED_READ_REPORT: &str = "docs/reader.rst:5:5 cannot resolve \
     'open(os.environ[\"F\"])' from 'docs/reader.rst': \
     the specifier is not a string literal";

#[test]
fn doctest_text_example_unresolved_read_is_non_literal_import_with_a_report() {
    for path in ["tests/test_notes.txt", "docs/reader.rst", "docs/guide.md"] {
        let extraction = extract(path, TEXT_UNRESOLVED_READ);

        assert_eq!(
            extraction.non_literal_calls(),
            ["open(os.environ[\"F\"])"],
            "{path}"
        );
    }
    let extraction = extract("docs/reader.rst", TEXT_UNRESOLVED_READ);
    assert_eq!(
        reports(&extraction.diagnostics, ErrorCode::UnresolvedImport),
        [TEXT_UNRESOLVED_READ_REPORT]
    );
}

#[test]
fn unresolved_read_in_a_doctest_example_of_a_plain_python_file_is_not_reported() {
    let extraction = extract(
        "pkg/reader.py",
        "def read():\n    \"\"\"Reads.\n\n    >>> import os\n    >>> open(os.environ[\"F\"]).read()\n    \"\"\"\n",
    );

    assert!(extraction.non_literal_calls().is_empty());
}

#[test]
fn doctest_text_example_with_a_syntax_error_gives_no_path_ref_and_no_fact() {
    assert!(try_extract("docs/bad.txt", ">>> open(\"data/v.txt\"\n").is_none());
}

mod fixture_parameter_sites {
    use super::*;

    const TEMP_FIXTURES: &str = "import os\nimport pytest\n\n@pytest.fixture\ndef modules_tmp_path(tmp_path):\n    return tmp_path / \"modules_tmp\"\n\n@pytest.fixture\ndef site_packages(modules_tmp_path, monkeypatch):\n    monkeypatch.syspath_prepend(os.fspath(modules_tmp_path / \"lib\"))\n";

    #[test]
    fn sys_path_edit_from_a_fixture_parameter_is_left_to_the_taint_step() {
        let extraction = extract("tests/conftest.py", TEMP_FIXTURES);

        assert!(extraction.non_literal_calls().is_empty());
        assert!(extraction
            .fact
            .annotations
            .get(&soll_parser::python::PYTHON_FIXTURES)
            .is_some_and(|fixtures| fixtures.contains_key("modules_tmp_path")));
    }
}

#[test]
fn named_test_module_predicate_matches_conftest_and_both_test_name_forms() {
    use soll_parser::python::is_named_test_module;

    let named = [
        "conftest.py",
        "tests/conftest.py",
        "test_a.py",
        "pkg/test_a.py",
        "a_test.py",
        "pkg/x_test.py",
    ];
    let unnamed = [
        "pkg/a.py",
        "pkg/test_a.txt",
        "pkg/testa_.pyc",
        "tests/conftest.pyi",
        "pkg/attest.py",
        "test_dir/a.py",
    ];
    assert!(named.iter().all(|path| is_named_test_module(path)));
    assert!(!unnamed.iter().any(|path| is_named_test_module(path)));
}
