use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use soll_core::annotations::Annotations;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath, Vfs, WorkspaceTopology,
};
use soll_facts::custom::rust_path_refs::RUST_PATH_REFS;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_parser::types::ParsedFile;

const FEW: usize = 20;
const MANY: usize = 2000;
const EXCLUDED_DIR: &str = "/p/fuzz";
const EXCLUDED_MANIFEST: &str = "/p/fuzz/Cargo.toml";

struct CountingFs {
    inner: MemoryFs,
    manifest_reads: AtomicUsize,
    directory_reads: AtomicUsize,
}

impl CountingFs {
    fn count_read(&self, path: &Path) {
        if path == Path::new(EXCLUDED_MANIFEST) {
            self.manifest_reads.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.count_read(path);
        self.inner.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.count_read(path);
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        if dir.starts_with(EXCLUDED_DIR) {
            self.directory_reads.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn disk(dependency_dir: &str) -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file(
        "/p/Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"shared\", \"other\"]\nexclude = [\"fuzz\"]\n",
    );
    for name in ["shared", "other"] {
        vfs.add_file(&format!("/p/{name}/Cargo.toml"), &manifest(name, ""));
        vfs.add_file(&format!("/p/{name}/src/lib.rs"), "");
        vfs.add_file(&format!("/p/{name}/src/m.rs"), "");
    }
    vfs.add_file(
        EXCLUDED_MANIFEST,
        &manifest(
            "fz",
            &format!("\n[dependencies]\nshared = {{ path = \"../{dependency_dir}\" }}\n"),
        ),
    );
    vfs.add_file("/p/fuzz/src/lib.rs", "");
    vfs
}

struct Outcome {
    graph: ImportGraph,
    interner: Interner,
    manifest_reads: usize,
    directory_reads: usize,
}

impl Outcome {
    fn targets_of(&mut self, from: &str) -> Vec<String> {
        let from_id = FileId::from_root_relative(
            &RootRelativePath::new(from.to_string()),
            &mut self.interner,
        );
        let mut targets: Vec<String> = self
            .graph
            .imports(from_id)
            .map(|edge| edge.to.resolve(&self.interner).to_string())
            .collect();
        targets.sort();
        targets
    }
}

fn reduce(files: usize, dependency_dir: &str, existing: Option<(&str, &str)>) -> Outcome {
    reduce_with(&RustPathEdgeReducer::new(), files, dependency_dir, existing)
}

fn reduce_with(
    reducer: &RustPathEdgeReducer,
    files: usize,
    dependency_dir: &str,
    existing: Option<(&str, &str)>,
) -> Outcome {
    let mut inner = disk(dependency_dir);
    let mut interner = Interner::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut paths: Vec<(String, bool)> = [
        "shared/src/lib.rs",
        "shared/src/m.rs",
        "other/src/lib.rs",
        "other/src/m.rs",
        "fuzz/src/lib.rs",
    ]
    .iter()
    .map(|path| (path.to_string(), false))
    .collect();
    for file in 0..files {
        let path = format!("fuzz/tests/t{file}.rs");
        inner.add_file(&format!("/p/{path}"), "");
        paths.push((path, true));
    }
    let refs: HashMap<String, String> = HashMap::from([
        ("shared::m::f".to_string(), "ExternCrate".to_string()),
        ("shared::g".to_string(), "ExternCrate".to_string()),
    ]);
    for (path, has_refs) in paths {
        let path = RootRelativePath::new(path);
        let file_id = FileId::from_root_relative(&path, &mut interner);
        let mut annotations = Annotations::new();
        if has_refs {
            annotations.set_map(&RUST_PATH_REFS, &refs);
        }
        graph.add_node(FileNode {
            file_id,
            path: path.clone(),
            annotations: annotations.clone(),
        });
        facts.insert(FileFact {
            file_id,
            path,
            category: FileCategory::Source(Language::Rust),
            content_hash: ContentHash::from_bytes(b"stub"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations,
        });
    }
    if let Some((from, to)) = existing {
        let from =
            FileId::from_root_relative(&RootRelativePath::new(from.to_string()), &mut interner);
        let to = FileId::from_root_relative(&RootRelativePath::new(to.to_string()), &mut interner);
        graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }
    let vfs = CountingFs {
        inner,
        manifest_reads: AtomicUsize::new(0),
        directory_reads: AtomicUsize::new(0),
    };
    let topology = WorkspaceTopology::empty();
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    {
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/p"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };
        reducer.reduce(&mut ctx);
    }
    Outcome {
        graph,
        interner,
        manifest_reads: vfs.manifest_reads.load(Ordering::SeqCst),
        directory_reads: vfs.directory_reads.load(Ordering::SeqCst),
    }
}

#[test]
fn reads_of_an_excluded_package_do_not_grow_with_its_files() {
    let few = reduce(FEW, "shared", None);
    let many = reduce(MANY, "shared", None);
    assert!(few.manifest_reads >= 1, "the manifest was never read");
    assert!(few.directory_reads >= 1, "the directory was never read");
    assert_eq!(
        (many.manifest_reads, many.directory_reads),
        (few.manifest_reads, few.directory_reads),
        "manifest and directory reads grew with the files"
    );
}

#[test]
fn an_excluded_package_is_read_a_pinned_number_of_times() {
    let outcome = reduce(MANY, "shared", None);
    assert_eq!(outcome.manifest_reads, 4, "manifest reads");
    assert_eq!(outcome.directory_reads, 4, "directory reads");
}

#[test]
fn each_file_of_an_excluded_package_gets_the_edge_to_the_dependency() {
    let mut outcome = reduce(FEW, "shared", None);
    for file in [0, FEW - 1] {
        let targets = outcome.targets_of(&format!("fuzz/tests/t{file}.rs"));
        assert!(
            targets.contains(&"shared/src/lib.rs".to_string()),
            "targets of t{file}: {targets:?}"
        );
    }
}

#[test]
fn an_edge_that_another_reducer_made_stays_next_to_the_new_edge() {
    let mut outcome = reduce(FEW, "shared", Some(("fuzz/tests/t0.rs", "other/src/m.rs")));
    let targets = outcome.targets_of("fuzz/tests/t0.rs");
    assert!(
        targets.contains(&"other/src/m.rs".to_string()),
        "{targets:?}"
    );
    assert!(
        targets.contains(&"shared/src/lib.rs".to_string()),
        "{targets:?}"
    );
}

#[test]
fn a_changed_dependency_takes_effect_in_the_next_run() {
    let mut first = reduce(FEW, "shared", None);
    let mut second = reduce(FEW, "other", None);
    let first_targets = first.targets_of("fuzz/tests/t0.rs");
    let second_targets = second.targets_of("fuzz/tests/t0.rs");
    assert!(first_targets.contains(&"shared/src/lib.rs".to_string()));
    assert!(
        second_targets.contains(&"other/src/lib.rs".to_string()),
        "{second_targets:?}"
    );
    assert!(!second_targets.contains(&"shared/src/lib.rs".to_string()));
}

#[test]
fn one_reducer_instance_does_not_keep_the_package_between_runs() {
    let reducer = RustPathEdgeReducer::new();
    let mut first = reduce_with(&reducer, FEW, "shared", None);
    let mut second = reduce_with(&reducer, FEW, "other", None);
    assert!(first
        .targets_of("fuzz/tests/t0.rs")
        .contains(&"shared/src/lib.rs".to_string()));
    let targets = second.targets_of("fuzz/tests/t0.rs");
    assert!(
        targets.contains(&"other/src/lib.rs".to_string()),
        "{targets:?}"
    );
    assert!(!targets.contains(&"shared/src/lib.rs".to_string()));
    assert_eq!(second.manifest_reads, first.manifest_reads);
}
