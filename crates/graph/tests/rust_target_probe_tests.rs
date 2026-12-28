use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use soll_core::annotations::Annotations;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, ModuleSpecifier, RootRelativePath, Vfs,
    WorkspacePackage, WorkspaceTopology,
};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_parser::rust::RUST_KIND;
use soll_parser::types::ParsedFile;

const MODULES: usize = 12;
const USES: usize = 4;

struct CountingFs<'a> {
    inner: &'a MemoryFs,
    probes: AtomicUsize,
}

impl Vfs for CountingFs<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.inner.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.probes.fetch_add(1, Ordering::Relaxed);
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

struct Run {
    probes: usize,
    edges: usize,
}

fn kinds_of(entries: &[(String, &str)]) -> Annotations {
    let kinds: HashMap<String, String> = entries
        .iter()
        .map(|(name, kind)| (name.clone(), (*kind).to_string()))
        .collect();
    let mut annotations = Annotations::new();
    annotations.set_map(&RUST_KIND, &kinds);
    annotations
}

fn run_with_targets(targets: usize) -> Run {
    let mut interner = Interner::new();
    let mut vfs = MemoryFs::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut files: Vec<(String, Annotations)> = Vec::new();
    let mut declarations: Vec<(String, String, String)> = Vec::new();
    vfs.add_file(
        "/p/crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    files.push(("crates/alpha/src/lib.rs".to_string(), Annotations::new()));
    for target in 0..targets {
        let path = format!("crates/alpha/tests/t{target}.rs");
        let kinds = kinds_of(&[("common".to_string(), "ModDeclaration")]);
        declarations.push((
            path.clone(),
            "crates/alpha/tests/common/mod.rs".to_string(),
            "common".to_string(),
        ));
        files.push((path, kinds));
    }
    let names: Vec<(String, &str)> = (0..MODULES)
        .map(|module| (format!("m{module}"), "ModDeclaration"))
        .collect();
    files.push((
        "crates/alpha/tests/common/mod.rs".to_string(),
        kinds_of(&names),
    ));
    for module in 0..MODULES {
        let path = format!("crates/alpha/tests/common/m{module}.rs");
        declarations.push((
            "crates/alpha/tests/common/mod.rs".to_string(),
            path.clone(),
            format!("m{module}"),
        ));
        let uses: Vec<(String, &str)> = (1..=USES)
            .map(|step| {
                (
                    format!("common::m{}", (module + step) % MODULES),
                    "CrateRelative",
                )
            })
            .collect();
        files.push((path, kinds_of(&uses)));
    }
    for (file, annotations) in files {
        vfs.add_file(&format!("/p/{file}"), "");
        let path = RootRelativePath::new(file);
        let file_id = FileId::from_root_relative(&path, &mut interner);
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
    for (from, to, name) in declarations {
        let from = FileId::from_root_relative(&RootRelativePath::new(from), &mut interner);
        let to = FileId::from_root_relative(&RootRelativePath::new(to), &mut interner);
        graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: Some(ModuleSpecifier::new(interner.intern(&name))),
        });
    }
    let topology = WorkspaceTopology::new(
        PathBuf::from("/p"),
        vec![WorkspacePackage {
            name: "alpha".to_string(),
            path: PathBuf::from("crates/alpha"),
            main_entry: None,
            source_entry: Some("src/lib.rs".to_string()),
        }],
    );
    let counting = CountingFs {
        inner: &vfs,
        probes: AtomicUsize::new(0),
    };
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    {
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &counting,
            root: Path::new("/p"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };
        RustPathEdgeReducer::new().reduce(&mut ctx);
    }
    let edges = (0..MODULES)
        .map(|module| {
            let from = FileId::from_root_relative(
                &RootRelativePath::new(format!("crates/alpha/tests/common/m{module}.rs")),
                &mut interner,
            );
            graph
                .imports(from)
                .filter(|edge| edge.raw_specifier.is_none())
                .count()
        })
        .sum();
    Run {
        probes: counting.probes.load(Ordering::Relaxed),
        edges,
    }
}

#[test]
fn the_probes_of_a_shared_module_do_not_grow_with_the_targets_that_share_it() {
    let few = run_with_targets(4);
    let many = run_with_targets(40);

    assert_eq!(
        few.edges,
        MODULES * USES,
        "every crate use of a shared module adds its edge"
    );
    assert_eq!(many.edges, few.edges);
    assert_eq!(
        many.probes, few.probes,
        "probes with 40 targets must equal the probes with 4 targets"
    );
}
