//! Tests for VitestAliasReducer — verifies Vitest alias specifier resolution.
//!
//! The reducer reads `"vitest_aliases"` annotations from graph nodes,
//! deserializes them as `AliasMap`, and rewrites matching specifiers.
//! Test files get both test.alias and resolve.alias entries merged;
//! non-test files get only resolve.alias entries.
//! Files without the annotation are skipped.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::vitest_alias::VitestAliasReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::types::ParsedFile;
use soll_resolver::alias::{AliasEntry, AliasMap};

/// Build an empty ParsedFile for testing.
fn empty_parsed_file(file_id: FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
        virtual_nodes: vec![],
    }
}

/// Build a minimal FileFact for a given path.
fn make_source_fact(path: &str, interner: &mut Interner) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::TypeScript,
        ),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: empty_parsed_file(file_id),
        annotations: Annotations::new(),
    }
}

/// Add a FileNode to the graph with optional `vitest_aliases` annotation.
fn add_node_with_aliases(
    graph: &mut ImportGraph,
    path: &str,
    interner: &mut Interner,
    alias_map: Option<&AliasMap>,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    if let Some(map) = alias_map {
        annotations.set("vitest_aliases", map);
    }
    graph.add_node(FileNode {
        file_id,
        path: rpath,
        annotations,
    });
    file_id
}

/// Add a target FileNode to the graph (the file that an alias resolves to).
fn add_target_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    graph.add_node(FileNode {
        file_id,
        path: rpath,
        annotations: Annotations::new(),
    });
    file_id
}

/// Run the VitestAliasReducer for a single specifier from a given file.
fn run_alias_reducer(
    specifier: &str,
    from_file: &str,
    facts: &FactsMap,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    fs: &MemoryFs,
) -> SpecifierResolution {
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let topology = WorkspaceTopology::empty();
    let root = Path::new("/p");
    let reducer = VitestAliasReducer;
    let mut ctx = ReducerContext {
        graph,
        facts,
        interner,
        vfs: fs,
        root,
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.resolve_specifier(specifier, Path::new(from_file), &mut ctx)
}

// --- Test: alias rewrite for test file (gets both test.alias and resolve.alias) ---

#[test]
fn vitest_alias_reducer_rewrites_alias_for_test_file() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Create an AliasMap with both test-level and resolve-level aliases.
    // test.alias entries come first (higher priority).
    let alias_map = AliasMap {
        entries: vec![
            AliasEntry {
                find: "@test-utils".to_owned(),
                replacement: "src/test-helpers".to_owned(),
            },
            AliasEntry {
                find: "@app".to_owned(),
                replacement: "src".to_owned(),
            },
        ],
    };

    // Add the test file node with vitest_aliases annotation.
    let _from_id = add_node_with_aliases(
        &mut graph,
        "src/app.test.ts",
        &mut interner,
        Some(&alias_map),
    );

    // Add the target file that the alias resolves to.
    let target_id = add_target_node(&mut graph, "src/test-helpers", &mut interner);

    // Add a fact for the test file.
    let fact = make_source_fact("src/app.test.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "@test-utils",
        "src/app.test.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved { file_id: target_id },
        "test file should resolve @test-utils via vitest_aliases annotation"
    );
}

// --- Test: alias rewrite for non-test file (gets only resolve.alias) ---

#[test]
fn vitest_alias_reducer_rewrites_alias_for_non_test_file() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Non-test files only get resolve.alias entries.
    let alias_map = AliasMap {
        entries: vec![AliasEntry {
            find: "@app".to_owned(),
            replacement: "src".to_owned(),
        }],
    };

    // Add source file node with aliases.
    let _from_id =
        add_node_with_aliases(&mut graph, "src/utils.ts", &mut interner, Some(&alias_map));

    // Add the target.
    let target_id = add_target_node(&mut graph, "src", &mut interner);

    let fact = make_source_fact("src/utils.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "@app",
        "src/utils.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved { file_id: target_id },
        "non-test file should resolve @app via vitest_aliases annotation"
    );
}

// --- Test: skip when no vitest_aliases annotation present ---

#[test]
fn vitest_alias_reducer_skips_when_no_annotation() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Add a file node WITHOUT vitest_aliases annotation.
    let _from_id = add_node_with_aliases(&mut graph, "src/plain.ts", &mut interner, None);

    let fact = make_source_fact("src/plain.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "@app/utils",
        "src/plain.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Skip,
        "should skip when file has no vitest_aliases annotation"
    );
}

// --- Test: test.alias overrides resolve.alias (test.alias entries come first = higher priority) ---

#[test]
fn vitest_alias_reducer_test_alias_overrides_resolve_alias() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Both test.alias and resolve.alias define @app, but test.alias (first) wins.
    let alias_map = AliasMap {
        entries: vec![
            // test.alias entry (higher priority — comes first)
            AliasEntry {
                find: "@app".to_owned(),
                replacement: "src/test-mock".to_owned(),
            },
            // resolve.alias entry (lower priority — comes second)
            AliasEntry {
                find: "@app".to_owned(),
                replacement: "src/real".to_owned(),
            },
        ],
    };

    let _from_id = add_node_with_aliases(
        &mut graph,
        "src/app.test.ts",
        &mut interner,
        Some(&alias_map),
    );

    // The test.alias target.
    let test_target_id = add_target_node(&mut graph, "src/test-mock", &mut interner);

    // The resolve.alias target (should NOT be chosen).
    let _resolve_target_id = add_target_node(&mut graph, "src/real", &mut interner);

    let fact = make_source_fact("src/app.test.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "@app",
        "src/app.test.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved {
            file_id: test_target_id,
        },
        "test.alias should win over resolve.alias (first match wins)"
    );
}

// --- Test: alias with subpath preserves suffix ---

#[test]
fn vitest_alias_reducer_preserves_subpath() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let alias_map = AliasMap {
        entries: vec![AliasEntry {
            find: "@app".to_owned(),
            replacement: "src".to_owned(),
        }],
    };

    let _from_id = add_node_with_aliases(
        &mut graph,
        "src/app.test.ts",
        &mut interner,
        Some(&alias_map),
    );

    // @app/utils should resolve to src/utils.
    let target_id = add_target_node(&mut graph, "src/utils", &mut interner);

    let fact = make_source_fact("src/app.test.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "@app/utils",
        "src/app.test.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved { file_id: target_id },
        "alias with subpath should resolve @app/utils to src/utils"
    );
}

// --- Test: no alias match returns Skip ---

#[test]
fn vitest_alias_reducer_skips_when_no_match() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let alias_map = AliasMap {
        entries: vec![AliasEntry {
            find: "@app".to_owned(),
            replacement: "src".to_owned(),
        }],
    };

    let _from_id = add_node_with_aliases(
        &mut graph,
        "src/app.test.ts",
        &mut interner,
        Some(&alias_map),
    );

    let fact = make_source_fact("src/app.test.ts", &mut interner);
    facts.insert(fact);

    let fs = MemoryFs::new();
    let result = run_alias_reducer(
        "lodash",
        "src/app.test.ts",
        &facts,
        &mut graph,
        &mut interner,
        &fs,
    );

    assert_eq!(
        result,
        SpecifierResolution::Skip,
        "specifier that does not match any alias entry should return Skip"
    );
}
