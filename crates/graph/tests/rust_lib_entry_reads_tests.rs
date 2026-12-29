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
use soll_facts::custom::rust_path_refs::RUST_PATH_REFS;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust::RustReducer;
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::{GraphReducer, SpecifierReducer};
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_parser::rust::RUST_KIND;
use soll_parser::types::ParsedFile;

const FEW: usize = 20;
const MANY: usize = 6400;
const PER_FILE: usize = 20;
const SHARED_MANIFEST: &str = "/p/shared/Cargo.toml";

struct CountingFs {
    inner: MemoryFs,
    manifest_reads: AtomicUsize,
}

impl CountingFs {
    fn count(&self, path: &Path) {
        if path == Path::new(SHARED_MANIFEST) {
            self.manifest_reads.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.count(path);
        self.inner.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.count(path);
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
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

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn disk(lib_path: &str) -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file(
        "/p/Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"engine\", \"legacy\", \"shared\"]\n\n\
         [workspace.dependencies]\nengine = { path = \"engine\", package = \"engine-core\" }\n",
    );
    vfs.add_file("/p/engine/Cargo.toml", &manifest("engine-core", ""));
    vfs.add_file("/p/engine/src/lib.rs", "");
    vfs.add_file("/p/legacy/Cargo.toml", &manifest("engine", ""));
    vfs.add_file("/p/legacy/src/lib.rs", "");
    vfs.add_file(
        SHARED_MANIFEST,
        &manifest("shared", &format!("\n[lib]\npath = \"{lib_path}\"\n")),
    );
    vfs.add_file(&format!("/p/shared/{lib_path}"), "");
    vfs.add_file(
        "/p/app/Cargo.toml",
        &manifest(
            "app",
            "\n[dependencies]\nengine = { workspace = true }\nshared = { path = \"../shared\" }\n\
             ren = { path = \"../shared\", package = \"shared\" }\n",
        ),
    );
    vfs.add_file("/p/app/src/lib.rs", "");
    vfs
}

struct Outcome {
    graph: ImportGraph,
    interner: Interner,
    manifest_reads: usize,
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

fn reduce(references: usize, lib_path: &str) -> Outcome {
    let mut inner = disk(lib_path);
    let mut interner = Interner::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut refs: HashMap<String, String> = HashMap::new();
    for call in 0..PER_FILE / 2 {
        refs.insert(format!("engine::f{call}"), "ExternCrate".to_string());
        refs.insert(format!("shared::f{call}"), "ExternCrate".to_string());
    }
    let mut files: Vec<(String, bool)> = [
        "engine/src/lib.rs",
        "legacy/src/lib.rs",
        "shared/lib/entry.rs",
        "shared/other/entry.rs",
        "app/src/lib.rs",
    ]
    .iter()
    .map(|file| (file.to_string(), false))
    .collect();
    for file in 0..references / PER_FILE {
        let path = format!("app/tests/t{file}.rs");
        inner.add_file(&format!("/p/{path}"), "");
        files.push((path, true));
    }
    for (file, has_refs) in files {
        let path = RootRelativePath::new(file);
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
    let from_id = FileId::from_root_relative(
        &RootRelativePath::new("app/tests/t0.rs".to_string()),
        &mut interner,
    );
    let to_id = FileId::from_root_relative(
        &RootRelativePath::new("legacy/src/lib.rs".to_string()),
        &mut interner,
    );
    graph.add_edge(FileEdge {
        from: from_id,
        to: to_id,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
    let vfs = CountingFs {
        inner,
        manifest_reads: AtomicUsize::new(0),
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
        RustPathEdgeReducer::new().reduce(&mut ctx);
    }
    Outcome {
        graph,
        interner,
        manifest_reads: vfs.manifest_reads.load(Ordering::SeqCst),
    }
}

#[test]
fn manifest_of_a_crate_with_a_lib_path_is_read_as_often_for_more_references() {
    let few = reduce(FEW, "lib/entry.rs").manifest_reads;
    let many = reduce(MANY, "lib/entry.rs").manifest_reads;
    assert!(few >= 1, "the manifest was never read");
    assert_eq!(many, few, "manifest reads grew from {few} to {many}");
}

#[test]
fn both_kinds_of_reference_keep_the_edge_of_main_and_add_the_lib_path_entry() {
    let mut outcome = reduce(FEW, "lib/entry.rs");
    assert_eq!(
        outcome.targets_of("app/tests/t0.rs"),
        vec![
            "engine/src/lib.rs".to_string(),
            "legacy/src/lib.rs".to_string(),
            "shared/lib/entry.rs".to_string(),
        ]
    );
}

#[test]
fn a_changed_lib_path_takes_effect_on_the_next_run() {
    let mut first = reduce(FEW, "lib/entry.rs");
    let mut second = reduce(FEW, "other/entry.rs");
    assert!(first
        .targets_of("app/tests/t0.rs")
        .contains(&"shared/lib/entry.rs".to_string()));
    let targets = second.targets_of("app/tests/t0.rs");
    assert!(targets.contains(&"shared/other/entry.rs".to_string()));
    assert!(!targets.contains(&"shared/lib/entry.rs".to_string()));
}

fn reads_of_use_lines(prefix: &str, references: usize, lib_path: &str) -> (usize, Vec<String>) {
    reads_of_use_lines_on(disk(lib_path), prefix, references)
}

fn reads_of_use_lines_on(
    mut inner: MemoryFs,
    prefix: &str,
    references: usize,
) -> (usize, Vec<String>) {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut calls: Vec<(String, String)> = Vec::new();
    for file in 0..references / PER_FILE {
        let path = format!("app/tests/t{file}.rs");
        inner.add_file(&format!("/p/{path}"), "");
        let kinds: HashMap<String, String> = (0..PER_FILE)
            .map(|line| {
                (
                    format!("{prefix}::f{file}_{line}"),
                    "ExternCrate".to_string(),
                )
            })
            .collect();
        let rel = RootRelativePath::new(path.clone());
        let file_id = FileId::from_root_relative(&rel, &mut interner);
        let mut annotations = Annotations::new();
        annotations.set_map(&RUST_KIND, &kinds);
        facts.insert(FileFact {
            file_id,
            path: rel,
            category: FileCategory::Source(Language::Rust),
            content_hash: ContentHash::from_bytes(b"stub"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: annotations.clone(),
            },
            annotations,
        });
        calls.extend(
            kinds
                .into_keys()
                .map(|specifier| (specifier, format!("/p/{path}"))),
        );
    }
    let vfs = CountingFs {
        inner,
        manifest_reads: AtomicUsize::new(0),
    };
    let mut graph = ImportGraph::default();
    let topology = WorkspaceTopology::new(
        PathBuf::from("/p"),
        ["app", "shared"]
            .iter()
            .map(|name| WorkspacePackage {
                name: name.to_string(),
                path: PathBuf::from(name),
                main_entry: None,
                source_entry: None,
            })
            .collect(),
    );
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let reducer = RustReducer::new();
    let mut resolved: Vec<String> = Vec::new();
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
        for (specifier, from) in &calls {
            let from = Path::new(from);
            if let SpecifierResolution::Resolved { file_id } =
                reducer.resolve_specifier(specifier, from, &mut ctx)
            {
                resolved.push(file_id.resolve(ctx.interner).to_string());
            }
            reducer.extra_resolutions(specifier, from, &mut ctx);
            for file_id in reducer.added_resolutions(specifier, from, &mut ctx) {
                resolved.push(file_id.resolve(ctx.interner).to_string());
            }
        }
    }
    (vfs.manifest_reads.load(Ordering::SeqCst), resolved)
}

fn assert_reads_stay_constant(prefix: &str) {
    let (few, resolved) = reads_of_use_lines(prefix, FEW, "lib/entry.rs");
    let (many, _) = reads_of_use_lines(prefix, MANY, "lib/entry.rs");
    assert!(few >= 1, "the manifest was never read");
    assert!(
        resolved.iter().any(|path| path == "shared/lib/entry.rs"),
        "no use line of {prefix} resolved to the lib entry"
    );
    assert_eq!(many, few, "manifest reads grew from {few} to {many}");
}

#[test]
fn use_lines_of_a_crate_with_a_lib_path_read_the_manifest_as_often_for_more_lines() {
    assert_reads_stay_constant("shared");
}

#[test]
fn use_lines_with_a_module_read_the_manifest_as_often_for_more_lines() {
    assert_reads_stay_constant("shared::m");
}

#[test]
fn use_lines_of_a_renamed_dependency_read_the_manifest_as_often_for_more_lines() {
    assert_reads_stay_constant("ren");
}

#[test]
fn a_changed_lib_path_takes_effect_for_the_use_lines_of_the_next_reducer() {
    let (_, first) = reads_of_use_lines("shared", FEW, "lib/entry.rs");
    let (_, second) = reads_of_use_lines("shared", FEW, "other/entry.rs");
    assert!(first.iter().any(|path| path == "shared/lib/entry.rs"));
    assert!(second.iter().any(|path| path == "shared/other/entry.rs"));
    assert!(!second.iter().any(|path| path == "shared/lib/entry.rs"));
}

#[test]
fn the_literal_entry_on_disk_comes_first_for_use_lines_and_needs_no_manifest_read() {
    let mut inner = disk("lib/entry.rs");
    inner.add_file("/p/shared/src/lib.rs", "");
    let (reads, resolved) = reads_of_use_lines_on(inner, "shared", FEW);
    assert!(resolved.iter().any(|path| path == "shared/src/lib.rs"));
    assert!(!resolved.iter().any(|path| path == "shared/lib/entry.rs"));
    let (all_reads, _) = reads_of_use_lines("shared", FEW, "lib/entry.rs");
    assert!(reads < all_reads, "reads {reads} against {all_reads}");
}
