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
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::types::ParsedFile;

const FEW: usize = 400;
const MANY: usize = 4000;

struct CountingFs {
    inner: MemoryFs,
    manifest_reads: AtomicUsize,
    directory_reads: AtomicUsize,
    stats: AtomicUsize,
}

impl CountingFs {
    fn count_read(&self, path: &Path) {
        if path.file_name().is_some_and(|name| name == "Cargo.toml") {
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
        self.stats.fetch_add(1, Ordering::SeqCst);
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.stats.fetch_add(1, Ordering::SeqCst);
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.directory_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn disk() -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file(
        "/p/Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"shared\", \"appa\"]\nexclude = [\"fuzz\"]\n",
    );
    vfs.add_file("/p/shared/Cargo.toml", &manifest("shared", ""));
    vfs.add_file("/p/shared/src/lib.rs", "pub mod m;\n");
    vfs.add_file("/p/shared/src/m.rs", "");
    let dependency = "\n[dependencies]\nshared = { path = \"../shared\" }\n";
    for name in ["appa", "fuzz"] {
        vfs.add_file(
            &format!("/p/{name}/Cargo.toml"),
            &manifest(name, dependency),
        );
        vfs.add_file(&format!("/p/{name}/src/lib.rs"), "pub mod m;\n");
        vfs.add_file(&format!("/p/{name}/src/m.rs"), "");
        vfs.add_file(&format!("/p/{name}/src/bin/alpha.rs"), "fn main() {}\n");
    }
    vfs
}

fn reference_kinds() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "crate path",
            vec![
                ("crate::m::f", "CrateRelative"),
                ("crate::m::g", "CrateUse"),
            ],
        ),
        (
            "dependency path",
            vec![
                ("shared::m::f", "ExternCrate"),
                ("shared::g", "ExternCrate"),
            ],
        ),
        (
            "binary of the package",
            vec![("CARGO_BIN_EXE_alpha", "BinExe")],
        ),
        (
            "use in an item macro",
            vec![("crate::m::F", "MacroCrateRelative")],
        ),
    ]
}

fn reads(package: &str, refs: &[(&str, &str)], files: usize) -> (usize, usize, usize) {
    let mut inner = disk();
    let mut interner = Interner::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut paths: Vec<(String, bool)> = ["shared", "appa", "fuzz"]
        .iter()
        .flat_map(|name| [format!("{name}/src/lib.rs"), format!("{name}/src/m.rs")])
        .map(|path| (path, false))
        .collect();
    for file in 0..files {
        let path = format!("{package}/tests/t{file}.rs");
        inner.add_file(&format!("/p/{path}"), "");
        paths.push((path, true));
    }
    let refs: HashMap<String, String> = refs
        .iter()
        .map(|(path, kind)| ((*path).to_string(), (*kind).to_string()))
        .collect();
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
    let vfs = CountingFs {
        inner,
        manifest_reads: AtomicUsize::new(0),
        directory_reads: AtomicUsize::new(0),
        stats: AtomicUsize::new(0),
    };
    let topology = WorkspaceTopology::empty();
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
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
    RustPathEdgeReducer::new().reduce(&mut ctx);
    (
        vfs.manifest_reads.load(Ordering::SeqCst),
        vfs.directory_reads.load(Ordering::SeqCst),
        vfs.stats.load(Ordering::SeqCst),
    )
}

fn assert_reads_do_not_grow(package: &str) {
    let mut failures = Vec::new();
    for (kind, refs) in reference_kinds() {
        let few = reads(package, &refs, FEW);
        let many = reads(package, &refs, MANY);
        println!(
            "{package} {kind}: {FEW} files {few:?}, {MANY} files {many:?} (manifest reads, directory reads, file checks)"
        );
        if (few.0, few.1) != (many.0, many.1) {
            failures.push(format!(
                "{kind}: {FEW} files {few:?}, {MANY} files {many:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "reads (manifest, directory) grew with the files of {package}: {failures:#?}"
    );
}

#[test]
fn reads_of_an_excluded_package_do_not_grow_with_its_files_for_each_kind_of_reference() {
    assert_reads_do_not_grow("fuzz");
}

#[test]
fn reads_of_a_member_package_do_not_grow_with_its_files_for_each_kind_of_reference() {
    assert_reads_do_not_grow("appa");
}
