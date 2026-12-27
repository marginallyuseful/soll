use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use soll_core::annotations::Annotations;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath, Vfs, WorkspacePackage,
    WorkspaceTopology,
};
use soll_facts::custom::rust_includes::RUST_INCLUDES;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust::RustReducer;
use soll_graph::reducer::builtins::rust_include_edges::RustIncludeEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::{GraphReducer, SpecifierReducer};
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::rust::{RUST_KIND, RUST_PATH_OVERRIDE};
use soll_parser::types::ParsedFile;

const FEW: usize = 400;
const MANY: usize = 4000;

struct CountingFs {
    inner: MemoryFs,
    manifest_reads: AtomicUsize,
    directory_reads: AtomicUsize,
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
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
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

#[derive(Clone, Copy)]
enum Kind {
    IncludeStr,
    ConcatManifestDir,
    PathAttribute,
}

fn manifest(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
}

fn disk() -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file(
        "/p/Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"appa\"]\nexclude = [\"fuzz\"]\n",
    );
    for name in ["appa", "fuzz"] {
        vfs.add_file(&format!("/p/{name}/Cargo.toml"), &manifest(name));
        vfs.add_file(&format!("/p/{name}/src/lib.rs"), "");
        vfs.add_file(&format!("/p/{name}/src/m.rs"), "");
    }
    vfs
}

fn annotated(path: &str, interner: &mut Interner, annotations: Annotations) -> FileFact {
    let path = RootRelativePath::new(path.to_string());
    let file_id = FileId::from_root_relative(&path, interner);
    FileFact {
        file_id,
        path,
        category: FileCategory::Source(Language::Rust),
        content_hash: ContentHash::from_bytes(b"stub"),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            annotations: annotations.clone(),
        },
        annotations,
    }
}

fn annotations_of(kind: Kind, file: usize) -> Annotations {
    let mut annotations = Annotations::new();
    match kind {
        Kind::IncludeStr => {
            let includes = HashMap::from([("Relative:../src/m.rs".into(), "include_str".into())]);
            annotations.set_map(&RUST_INCLUDES, &includes);
        }
        Kind::ConcatManifestDir => {
            let includes = HashMap::from([("Manifest:src/m.rs".into(), "include_str".into())]);
            annotations.set_map(&RUST_INCLUDES, &includes);
        }
        Kind::PathAttribute => {
            let name = format!("m{file}");
            let kinds = HashMap::from([(name.clone(), "ModDeclaration".to_string())]);
            annotations.set_map(&RUST_KIND, &kinds);
            let overrides = HashMap::from([(name, vec!["../src/m.rs".to_string()])]);
            annotations.set_map(&RUST_PATH_OVERRIDE, &overrides);
        }
    }
    annotations
}

fn reads(kind: Kind, package: &str, files: usize) -> (usize, usize, usize) {
    let mut inner = disk();
    let mut interner = Interner::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut paths = vec![
        (format!("{package}/src/lib.rs"), None),
        (format!("{package}/src/m.rs"), None),
    ];
    for file in 0..files {
        let path = format!("{package}/tests/t{file}.rs");
        inner.add_file(&format!("/p/{path}"), "");
        paths.push((path, Some(file)));
    }
    for (path, file) in &paths {
        let annotations = file.map_or_else(Annotations::new, |file| annotations_of(kind, file));
        let fact = annotated(path, &mut interner, annotations.clone());
        graph.add_node(FileNode {
            file_id: fact.file_id,
            path: fact.path.clone(),
            annotations,
        });
        facts.insert(fact);
    }
    let vfs = CountingFs {
        inner,
        manifest_reads: AtomicUsize::new(0),
        directory_reads: AtomicUsize::new(0),
    };
    let topology = WorkspaceTopology::new(
        PathBuf::from("/p"),
        vec![WorkspacePackage {
            name: package.to_string(),
            path: PathBuf::from(package),
            main_entry: None,
            source_entry: None,
        }],
    );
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
    let mut resolved = 0;
    match kind {
        Kind::IncludeStr | Kind::ConcatManifestDir => {
            RustIncludeEdgeReducer::new().reduce(&mut ctx)
        }
        Kind::PathAttribute => {
            let reducer = RustReducer::new();
            for file in 0..files {
                let from = format!("/p/{package}/tests/t{file}.rs");
                let specifier = format!("m{file}");
                let from = Path::new(&from);
                if matches!(
                    reducer.resolve_specifier(&specifier, from, &mut ctx),
                    soll_graph::reducer::types::SpecifierResolution::Resolved { .. }
                ) {
                    resolved += 1;
                }
            }
        }
    }
    let edges: usize = match kind {
        Kind::PathAttribute => resolved,
        _ => paths
            .iter()
            .filter_map(|(path, file)| file.map(|_| path))
            .map(|path| {
                let id =
                    FileId::from_root_relative(&RootRelativePath::new(path.clone()), ctx.interner);
                ctx.graph.imports(id).count()
            })
            .sum(),
    };
    (
        vfs.manifest_reads.load(Ordering::SeqCst),
        vfs.directory_reads.load(Ordering::SeqCst),
        edges,
    )
}

fn assert_reads(kind: Kind, label: &str, package: &str, constant: bool) {
    let few = reads(kind, package, FEW);
    let many = reads(kind, package, MANY);
    println!(
        "{package} {label}: {FEW} files {few:?}, {MANY} files {many:?} (manifest reads, directory reads, edges)"
    );
    assert_eq!(few.2, FEW, "{label}: not every file got its edge");
    assert_eq!(many.2, MANY, "{label}: not every file got its edge");
    let factor = if constant { 1 } else { MANY / FEW };
    assert!(
        many.0 <= few.0 * factor && many.1 <= few.1 * factor,
        "{label} in {package}: reads grew faster than {factor} times: {few:?} to {many:?}"
    );
}

#[test]
fn include_str_reads_grow_at_most_in_proportion_to_the_files_of_an_excluded_package() {
    assert_reads(Kind::IncludeStr, "include_str", "fuzz", false);
}

#[test]
fn include_str_reads_grow_at_most_in_proportion_to_the_files_of_a_member_package() {
    assert_reads(Kind::IncludeStr, "include_str", "appa", false);
}

#[test]
fn concat_manifest_dir_reads_grow_at_most_in_proportion_to_the_files_of_an_excluded_package() {
    assert_reads(
        Kind::ConcatManifestDir,
        "concat manifest dir",
        "fuzz",
        false,
    );
}

#[test]
fn concat_manifest_dir_reads_grow_at_most_in_proportion_to_the_files_of_a_member_package() {
    assert_reads(
        Kind::ConcatManifestDir,
        "concat manifest dir",
        "appa",
        false,
    );
}

#[test]
fn path_attribute_reads_do_not_grow_with_the_files_of_an_excluded_package() {
    assert_reads(Kind::PathAttribute, "path attribute", "fuzz", true);
}

#[test]
fn path_attribute_reads_do_not_grow_with_the_files_of_a_member_package() {
    assert_reads(Kind::PathAttribute, "path attribute", "appa", true);
}
