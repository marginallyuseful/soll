use std::collections::HashMap;
use std::path::{Path, PathBuf};

use soll_core::annotations::Annotations;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath, WorkspacePackage,
    WorkspaceTopology,
};
use soll_facts::custom::rust_path_refs::RUST_PATH_REFS;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::types::ParsedFile;

const FILES: [&str; 7] = [
    "crates/alpha/src/lib.rs",
    "crates/alpha/src/helper.rs",
    "crates/alpha/src/unit.rs",
    "crates/alpha/src/nested/mod.rs",
    "crates/alpha/src/nested/child.rs",
    "crates/alpha/src/nested/sibling.rs",
    "crates/beta/src/lib.rs",
];

fn topology() -> WorkspaceTopology {
    let package = |name: &str, path: &str| WorkspacePackage {
        name: name.to_string(),
        path: PathBuf::from(path),
        main_entry: None,
        source_entry: Some("src/lib.rs".to_string()),
    };
    WorkspaceTopology::new(
        PathBuf::from("/p"),
        vec![
            package("alpha", "crates/alpha"),
            package("beta", "crates/beta"),
        ],
    )
}

struct Outcome {
    graph: ImportGraph,
    interner: Interner,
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

fn reduce(from: &str, refs: &[(&str, &str)], existing: &[(&str, &str)]) -> Outcome {
    let mut interner = Interner::new();
    let mut vfs = MemoryFs::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let refs: HashMap<String, String> = refs
        .iter()
        .map(|(path, kind)| (path.to_string(), kind.to_string()))
        .collect();
    for file in FILES {
        vfs.add_file(&format!("/p/{file}"), "");
        let path = RootRelativePath::new(file.to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);
        let mut annotations = Annotations::new();
        if file == from {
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
    for (importer, target) in existing {
        let from_id =
            FileId::from_root_relative(&RootRelativePath::new(importer.to_string()), &mut interner);
        let to_id =
            FileId::from_root_relative(&RootRelativePath::new(target.to_string()), &mut interner);
        graph.add_edge(soll_graph::types::FileEdge {
            from: from_id,
            to: to_id,
            kind: soll_graph::types::EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }
    let topology = topology();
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
    Outcome { graph, interner }
}

const UNIT: &str = "crates/alpha/src/unit.rs";

#[test]
fn a_crate_path_adds_an_edge_to_the_module_file() {
    let mut outcome = reduce(UNIT, &[("crate::helper::h", "CrateRelative")], &[]);

    assert_eq!(
        outcome.targets_of(UNIT),
        vec!["crates/alpha/src/helper.rs".to_string()]
    );
}

#[test]
fn a_path_of_a_workspace_crate_adds_an_edge_to_its_entry_file() {
    let mut outcome = reduce(UNIT, &[("beta::util::f", "ExternCrate")], &[]);

    assert_eq!(
        outcome.targets_of(UNIT),
        vec!["crates/beta/src/lib.rs".to_string()]
    );
}

#[test]
fn a_super_path_from_a_module_file_adds_an_edge_to_the_sibling_file() {
    let child = "crates/alpha/src/nested/child.rs";
    let mut outcome = reduce(child, &[("super::sibling::f", "SuperRelative")], &[]);

    assert_eq!(
        outcome.targets_of(child),
        vec!["crates/alpha/src/nested/sibling.rs".to_string()]
    );
}

#[test]
fn a_second_super_step_adds_an_edge_to_the_file_of_the_grandparent_module() {
    let child = "crates/alpha/src/nested/child.rs";
    let mut outcome = reduce(child, &[("super::super::helper::h", "SuperRelative")], &[]);

    assert_eq!(
        outcome.targets_of(child),
        vec!["crates/alpha/src/helper.rs".to_string()]
    );
}

#[test]
fn a_self_path_adds_an_edge_to_the_child_module_file() {
    let nested = "crates/alpha/src/nested/mod.rs";
    let mut outcome = reduce(nested, &[("self::child::f", "SelfRelative")], &[]);

    assert_eq!(
        outcome.targets_of(nested),
        vec!["crates/alpha/src/nested/child.rs".to_string()]
    );
}

#[test]
fn a_path_of_a_crate_outside_the_workspace_adds_no_edge() {
    let mut outcome = reduce(
        UNIT,
        &[
            ("serde::Serialize", "ExternCrate"),
            ("tokio::spawn", "ExternCrate"),
        ],
        &[],
    );

    assert_eq!(outcome.targets_of(UNIT), Vec::<String>::new());
    assert!(outcome.graph.files_importing_external("serde").is_empty());
    assert!(outcome.graph.files_importing_external("tokio").is_empty());
}

#[test]
fn a_crate_path_without_a_module_file_adds_an_edge_to_the_crate_root() {
    let mut outcome = reduce(UNIT, &[("crate::missing::f", "CrateRelative")], &[]);

    assert_eq!(
        outcome.targets_of(UNIT),
        vec!["crates/alpha/src/lib.rs".to_string()]
    );
}

#[test]
fn a_super_path_to_an_item_of_the_parent_module_adds_an_edge_to_the_parent_module_file() {
    let child = "crates/alpha/src/nested/child.rs";
    let mut outcome = reduce(child, &[("super::f", "SuperRelative")], &[]);

    assert_eq!(
        outcome.targets_of(child),
        vec!["crates/alpha/src/nested/mod.rs".to_string()]
    );
}

#[test]
fn a_super_path_from_a_file_of_the_crate_root_module_adds_an_edge_to_the_crate_root() {
    let mut outcome = reduce(UNIT, &[("super::ROOT", "SuperRelative")], &[]);

    assert_eq!(
        outcome.targets_of(UNIT),
        vec!["crates/alpha/src/lib.rs".to_string()]
    );
}

#[test]
fn a_path_to_the_file_itself_adds_no_edge() {
    let mut outcome = reduce(UNIT, &[("crate::unit::f", "CrateRelative")], &[]);

    assert_eq!(outcome.targets_of(UNIT), Vec::<String>::new());
}

#[test]
fn a_path_to_a_file_that_the_import_already_reaches_adds_no_second_edge() {
    let mut outcome = reduce(
        UNIT,
        &[("crate::helper::h", "CrateRelative")],
        &[(UNIT, "crates/alpha/src/helper.rs")],
    );

    assert_eq!(
        outcome.targets_of(UNIT),
        vec!["crates/alpha/src/helper.rs".to_string()]
    );
}

#[test]
fn the_path_annotation_leaves_the_graph_node_after_the_reduction() {
    let outcome = reduce(UNIT, &[("crate::helper::h", "CrateRelative")], &[]);
    let mut interner = outcome.interner;
    let unit_id =
        FileId::from_root_relative(&RootRelativePath::new(UNIT.to_string()), &mut interner);

    let node = outcome.graph.node(unit_id).expect("node");

    assert!(!node.annotations.has(&RUST_PATH_REFS));
}
