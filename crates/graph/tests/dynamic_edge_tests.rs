//! Tests that the pipeline creates EdgeKind::Dynamic edges for dynamic imports.

use rustc_hash::FxHashSet;
use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::workspace::WorkspaceTopology;
use soll_core::{DiagnosticBag, FileId, MemoryFs, ModuleSpecifier, Span};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::exact_match::ExactMatchReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_parser::types::{ImportRecord, ParsedFile};
use std::path::PathBuf;

#[test]
fn pipeline_creates_dynamic_edge_for_is_dynamic_import() {
    let mut interner = Interner::new();

    let a_path = "src/a.ts";
    let b_path = "src/b.ts";
    let a_id = FileId::new(interner.intern(a_path));
    let b_id = FileId::new(interner.intern(b_path));
    let b_spec = ModuleSpecifier::new(interner.intern("./b.ts"));

    let fact_a = FileFact {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([1; 8]),
        parsed: ParsedFile {
            file_id: a_id,
            imports: vec![ImportRecord {
                all_specifiers_type: false,
                specifier: b_spec,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: true,
                span: Span { start: 0, end: 20 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let fact_b = FileFact {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([2; 8]),
        parsed: ParsedFile {
            file_id: b_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let mut facts = FactsMap::new();
    facts.insert(fact_a);
    facts.insert(fact_b);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        annotations: Annotations::new(),
    });

    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import('./b')");
    fs.add_file("/project/src/b.ts", "export {}");
    let mut diagnostics = DiagnosticBag::new();
    let topology = WorkspaceTopology::empty();

    let mut file_set = FxHashSet::default();
    file_set.insert("src/a.ts".to_string());
    file_set.insert("src/b.ts".to_string());

    let pipeline = Pipeline::new().add_specifier_reducer(ExactMatchReducer::default());

    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        root: &root,
        vfs: &fs,
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: Some(&file_set),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };

    pipeline.execute(&mut ctx, None);

    // Verify edge from a -> b exists with EdgeKind::Dynamic
    let edges: Vec<_> = graph.imports(a_id).collect();
    assert_eq!(edges.len(), 1, "expected exactly one edge from a");
    assert_eq!(edges[0].to, b_id);
    assert_eq!(
        edges[0].kind,
        EdgeKind::Dynamic,
        "edge should be Dynamic for is_dynamic import"
    );
}

#[test]
fn pipeline_creates_resolved_edge_for_static_import() {
    let mut interner = Interner::new();

    let a_path = "src/a.ts";
    let b_path = "src/b.ts";
    let a_id = FileId::new(interner.intern(a_path));
    let b_id = FileId::new(interner.intern(b_path));
    let b_spec = ModuleSpecifier::new(interner.intern("./b.ts"));

    let fact_a = FileFact {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([1; 8]),
        parsed: ParsedFile {
            file_id: a_id,
            imports: vec![ImportRecord {
                all_specifiers_type: false,
                specifier: b_spec,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span: Span { start: 0, end: 20 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let fact_b = FileFact {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([2; 8]),
        parsed: ParsedFile {
            file_id: b_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let mut facts = FactsMap::new();
    facts.insert(fact_a);
    facts.insert(fact_b);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        annotations: Annotations::new(),
    });

    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import './b'");
    fs.add_file("/project/src/b.ts", "export {}");
    let mut diagnostics = DiagnosticBag::new();
    let topology = WorkspaceTopology::empty();

    let mut file_set = FxHashSet::default();
    file_set.insert("src/a.ts".to_string());
    file_set.insert("src/b.ts".to_string());

    let pipeline = Pipeline::new().add_specifier_reducer(ExactMatchReducer::default());

    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        root: &root,
        vfs: &fs,
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: Some(&file_set),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };

    pipeline.execute(&mut ctx, None);

    let edges: Vec<_> = graph.imports(a_id).collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].to, b_id);
    assert_eq!(
        edges[0].kind,
        EdgeKind::Resolved,
        "edge should be Resolved for static import"
    );
}
