//! Tests for the RustReducer specifier reducer and pipeline wiring.
//!
//! Verifies that RustReducer:
//! - skips non-Rust files
//! - resolves `mod foo;` declarations (ModDeclaration kind)
//! - resolves `crate::` paths (CrateRelative kind)
//! - resolves `super::` paths (SuperRelative kind)
//! - resolves `self::` paths (SelfRelative kind)
//! - resolves cross-crate workspace imports (ExternCrate kind)
//! - returns External for unknown extern crates
//! - returns Unresolved when the target file is absent
//! - reports the correct name
//!
//! Also verifies that compose_pipeline always includes RustReducer.

use std::collections::HashMap;
use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::config::SollConfig;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath, WorkspacePackage,
    WorkspaceTopology,
};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_parser::types::ParsedFile;

use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::reducer::builtins::rust::RustReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::ImportGraph;

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Inserts a stub `FileFact` into `facts` for the given root-relative path,
/// optionally attaching a `rust.kind` annotation map to the parsed and the merged annotations.
///
/// The `kind_map` entries map specifier strings to kind strings as produced by
/// the Rust parser (e.g. `"bar" -> "ModDeclaration"`).
fn insert_rust_fact(
    facts: &mut FactsMap,
    interner: &mut Interner,
    rel_path: &str,
    kind_map: HashMap<String, String>,
) -> FileId {
    let path = RootRelativePath::new(rel_path.to_string());
    let file_id = FileId::from_root_relative(&path, interner);

    let mut parsed_annotations = Annotations::new();
    if !kind_map.is_empty() {
        parsed_annotations.set_map(&soll_parser::rust::RUST_KIND, &kind_map);
    }

    let fact = FileFact {
        file_id,
        path,
        category: FileCategory::Source(Language::Rust),
        content_hash: ContentHash::from_bytes(b"stub"),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            annotations: parsed_annotations.clone(),
        },
        annotations: parsed_annotations,
    };

    facts.insert(fact);
    file_id
}

/// Creates a minimal `WorkspaceTopology` with a single crate.
///
/// `crate_rel_path` is the path relative to the workspace root (e.g.
/// `"crates/alpha"`). `crate_name` is the Cargo package name.
fn single_crate_topology(crate_rel_path: &str, crate_name: &str) -> WorkspaceTopology {
    let pkg = WorkspacePackage {
        name: crate_name.to_string(),
        path: std::path::PathBuf::from(crate_rel_path),
        main_entry: None,
        source_entry: Some("src/lib.rs".to_string()),
    };
    WorkspaceTopology::new(std::path::PathBuf::from("/p"), vec![pkg])
}

/// Creates a minimal `ReducerContext` with the given components.
fn make_ctx<'a>(
    graph: &'a mut ImportGraph,
    interner: &'a mut Interner,
    vfs: &'a dyn soll_core::Vfs,
    diagnostics: &'a mut DiagnosticBag,
    topology: &'a WorkspaceTopology,
    facts: &'a FactsMap,
    reducer_cache: &'a mut ReducerCache,
) -> ReducerContext<'a> {
    ReducerContext {
        graph,
        facts,
        interner,
        vfs,
        root: Path::new("/p"),
        diagnostics,
        topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

mod rust_reducer {
    use super::*;

    // --- Name ---

    #[test]
    fn name_is_rust() {
        let reducer = RustReducer::new();
        assert_eq!(reducer.name(), "Rust");
    }

    // --- Extension gating ---

    #[test]
    fn skips_non_rust_files() {
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();
        vfs.add_file("/p/src/lib.rs", "");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::new();
        let mut cache = ReducerCache::new();

        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier("bar", Path::new("/p/src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "RustReducer must skip non-Rust files"
        );
    }

    #[test]
    fn skips_kotlin_files() {
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::new();
        let mut cache = ReducerCache::new();

        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier(
            "com.example.Foo",
            Path::new("/p/src/main/kotlin/App.kt"),
            &mut ctx,
        );

        assert_eq!(result, SpecifierResolution::Skip);
    }

    // --- ModDeclaration resolution ---

    #[test]
    fn resolves_mod_declaration_to_sibling_file() {
        // Setup: crate at /p/crates/alpha, file /p/crates/alpha/src/lib.rs
        // imports `mod bar;` which maps to /p/crates/alpha/src/bar.rs
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        // The declaring file and its sibling module.
        vfs.add_file("/p/crates/alpha/src/lib.rs", "mod bar;");
        vfs.add_file("/p/crates/alpha/src/bar.rs", "pub fn do_it() {}");

        // Workspace topology so the reducer can find the crate root.
        let topology = single_crate_topology("crates/alpha", "alpha");

        // FactsMap: lib.rs fact with rust.kind annotation.
        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("bar".to_string(), "ModDeclaration".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        // Compute expected FileId for bar.rs.
        let bar_rel = RootRelativePath::new("crates/alpha/src/bar.rs".to_string());
        let expected_file_id = FileId::from_root_relative(&bar_rel, &mut interner);

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("bar", Path::new("/p/crates/alpha/src/lib.rs"), &mut ctx);

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "mod bar; should resolve to src/bar.rs"
        );
    }

    // --- CrateRelative resolution ---

    #[test]
    fn resolves_crate_relative_path() {
        // crate::models::user → /p/crates/alpha/src/models/user.rs
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "use crate::models::user;");
        vfs.add_file("/p/crates/alpha/src/models/user.rs", "pub struct User;");

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("models::user".to_string(), "CrateRelative".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        let user_rel = RootRelativePath::new("crates/alpha/src/models/user.rs".to_string());
        let expected_file_id = FileId::from_root_relative(&user_rel, &mut interner);

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier(
            "models::user",
            Path::new("/p/crates/alpha/src/lib.rs"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "crate::models::user should resolve to src/models/user.rs"
        );
    }

    // --- SuperRelative resolution ---

    #[test]
    fn resolves_super_relative_path() {
        // use super::helper from /p/crates/alpha/src/foo/mod.rs → /p/crates/alpha/src/helper.rs
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "");
        vfs.add_file("/p/crates/alpha/src/foo/mod.rs", "use super::helper;");
        vfs.add_file("/p/crates/alpha/src/helper.rs", "pub fn help() {}");

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("helper".to_string(), "SuperRelative".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/foo/mod.rs",
            kind_map,
        );

        let helper_rel = RootRelativePath::new("crates/alpha/src/helper.rs".to_string());
        let expected_file_id = FileId::from_root_relative(&helper_rel, &mut interner);

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier(
            "helper",
            Path::new("/p/crates/alpha/src/foo/mod.rs"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "super::helper from foo/mod.rs should resolve to src/helper.rs"
        );
    }

    // --- SelfRelative resolution ---

    #[test]
    fn resolves_self_relative_path() {
        // use self::util from /p/crates/alpha/src/foo.rs → /p/crates/alpha/src/foo/util.rs
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "");
        vfs.add_file("/p/crates/alpha/src/foo.rs", "use self::util;");
        vfs.add_file("/p/crates/alpha/src/foo/util.rs", "pub fn util() {}");

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("util".to_string(), "SelfRelative".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/foo.rs",
            kind_map,
        );

        let util_rel = RootRelativePath::new("crates/alpha/src/foo/util.rs".to_string());
        let expected_file_id = FileId::from_root_relative(&util_rel, &mut interner);

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("util", Path::new("/p/crates/alpha/src/foo.rs"), &mut ctx);

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "self::util from foo.rs should resolve to src/foo/util.rs"
        );
    }

    // --- ExternCrate: workspace cross-crate resolution ---

    #[test]
    fn resolves_extern_crate_to_workspace_sibling() {
        // `use beta::Widget` from alpha/src/lib.rs → beta/src/lib.rs
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "use beta::Widget;");
        vfs.add_file("/p/crates/beta/src/lib.rs", "pub struct Widget;");

        // Two-crate workspace.
        let packages = vec![
            WorkspacePackage {
                name: "alpha".to_string(),
                path: std::path::PathBuf::from("crates/alpha"),
                main_entry: None,
                source_entry: Some("src/lib.rs".to_string()),
            },
            WorkspacePackage {
                name: "beta".to_string(),
                path: std::path::PathBuf::from("crates/beta"),
                main_entry: None,
                source_entry: Some("src/lib.rs".to_string()),
            },
        ];
        let topology = WorkspaceTopology::new(std::path::PathBuf::from("/p"), packages);

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("beta::Widget".to_string(), "ExternCrate".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        let beta_lib_rel = RootRelativePath::new("crates/beta/src/lib.rs".to_string());
        let expected_file_id = FileId::from_root_relative(&beta_lib_rel, &mut interner);

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier(
            "beta::Widget",
            Path::new("/p/crates/alpha/src/lib.rs"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "use beta::Widget should resolve to beta/src/lib.rs"
        );
    }

    // --- ExternCrate: unknown external crate ---

    #[test]
    fn returns_external_for_unknown_extern_crate() {
        // `use serde::Serialize` — serde is not in the workspace
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "use serde::Serialize;");

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("serde::Serialize".to_string(), "ExternCrate".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result = reducer.resolve_specifier(
            "serde::Serialize",
            Path::new("/p/crates/alpha/src/lib.rs"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "serde".to_string()
            },
            "unknown extern crate should yield External"
        );
    }

    // --- Missing target file → Unresolved ---

    #[test]
    fn returns_unresolved_when_target_absent() {
        // `mod missing;` where src/missing.rs does not exist
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();

        vfs.add_file("/p/crates/alpha/src/lib.rs", "mod missing;");
        // src/missing.rs intentionally absent

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("missing".to_string(), "ModDeclaration".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("missing", Path::new("/p/crates/alpha/src/lib.rs"), &mut ctx);

        assert_eq!(
            result,
            SpecifierResolution::Unresolved,
            "missing target file should yield Unresolved"
        );
    }

    // --- Unknown kind → Unresolved ---

    #[test]
    fn returns_unresolved_for_unknown_kind_string() {
        // If the kind annotation contains an unrecognized string, fall back to Unresolved
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        let topology = single_crate_topology("crates/alpha", "alpha");

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("foo".to_string(), "UnknownKind".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/alpha/src/lib.rs",
            kind_map,
        );

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("foo", Path::new("/p/crates/alpha/src/lib.rs"), &mut ctx);

        assert_eq!(result, SpecifierResolution::Unresolved);
    }

    // --- No fact for from_file (no annotation) → Unresolved ---

    #[test]
    fn returns_unresolved_when_no_fact_for_from_file() {
        // from_file is a .rs file but has no fact in the FactsMap
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        let topology = single_crate_topology("crates/alpha", "alpha");
        let facts = FactsMap::new(); // empty — no facts

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("bar", Path::new("/p/crates/alpha/src/lib.rs"), &mut ctx);

        assert_eq!(result, SpecifierResolution::Unresolved);
    }

    // --- Default impl ---

    #[test]
    fn default_constructs_same_as_new() {
        let a = RustReducer::new();
        let b = RustReducer::default();
        assert_eq!(a.name(), b.name());
    }

    // --- No owning crate found ---

    #[test]
    fn returns_unresolved_when_no_owning_crate() {
        // The from_file is a .rs file but outside all known crate directories
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        // Empty topology — no crates registered
        let topology = WorkspaceTopology::empty();

        let mut facts = FactsMap::new();
        let mut kind_map = HashMap::new();
        kind_map.insert("bar".to_string(), "ModDeclaration".to_string());
        insert_rust_fact(
            &mut facts,
            &mut interner,
            "crates/orphan/src/lib.rs",
            kind_map,
        );

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diags,
            &topology,
            &facts,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("bar", Path::new("/p/crates/orphan/src/lib.rs"), &mut ctx);

        assert_eq!(result, SpecifierResolution::Unresolved);
    }
}

mod rust_pipeline {
    use super::*;

    /// Builds a [`PluginReducers`] with only the Rust early specifier reducer.
    fn rust_plugin_reducers() -> PluginReducers {
        PluginReducers {
            early_specifier_reducers: vec![Box::new(RustReducer::new())],
            late_specifier_reducers: vec![],
            graph_reducers: vec![],
            enrichment_reducers: vec![],
        }
    }

    #[test]
    fn compose_pipeline_includes_rust_reducer_from_plugin() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, rust_plugin_reducers());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("Rust"),
            "compose_pipeline with Rust plugin reducer must include RustReducer; got: {debug}"
        );
    }

    #[test]
    fn rust_reducer_appears_before_exact_match() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, rust_plugin_reducers());
        let debug = format!("{:?}", pipeline);
        let rust_pos = debug.find("Rust").expect("RustReducer must be in pipeline");
        let exact_pos = debug
            .find("ExactMatch")
            .expect("ExactMatchReducer must be in pipeline");
        assert!(
            rust_pos < exact_pos,
            "RustReducer must appear before ExactMatchReducer in debug output"
        );
    }
}

mod rust_glob_specifier {
    use super::*;

    fn resolve(
        specifier: &str,
        from_rel: &str,
        kinds: &[(&str, &str)],
        path_overrides: &[(&str, &str)],
        files: &[&str],
    ) -> (SpecifierResolution, Interner) {
        let reducer = RustReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();
        for file in files {
            vfs.add_file(&format!("/p/{file}"), "");
        }
        let topology = single_crate_topology("crates/alpha", "alpha");

        let path = RootRelativePath::new(from_rel.to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);
        let to_map = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        let mut annotations = Annotations::new();
        annotations.set_map(&soll_parser::rust::RUST_KIND, &to_map(kinds));
        if !path_overrides.is_empty() {
            let declarations: HashMap<String, Vec<String>> = path_overrides
                .iter()
                .map(|(key, value)| (key.to_string(), vec![value.to_string()]))
                .collect();
            annotations.set_map(&soll_parser::rust::RUST_PATH_OVERRIDE, &declarations);
        }
        let mut facts = FactsMap::new();
        facts.insert(FileFact {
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
        });

        let mut diags = DiagnosticBag::new();
        let mut cache = ReducerCache::new();
        let result = {
            let mut ctx = make_ctx(
                &mut graph,
                &mut interner,
                &vfs,
                &mut diags,
                &topology,
                &facts,
                &mut cache,
            );
            reducer.resolve_specifier(specifier, Path::new(from_rel), &mut ctx)
        };
        (result, interner)
    }

    fn resolved(rel: &str, interner: &mut Interner) -> SpecifierResolution {
        let path = RootRelativePath::new(rel.to_string());
        SpecifierResolution::Resolved {
            file_id: FileId::from_root_relative(&path, interner),
        }
    }

    const NESTED: [&str; 4] = [
        "crates/alpha/src/lib.rs",
        "crates/alpha/src/x.rs",
        "crates/alpha/src/a.rs",
        "crates/alpha/src/a/x.rs",
    ];

    const NESTED_KINDS: [(&str, &str); 2] = [("x", "ModDeclaration"), ("x::*", "CrateRelative")];

    #[test]
    fn rust_glob_specifier_of_a_crate_path_resolves_to_the_crate_module() {
        let (result, mut interner) =
            resolve("x::*", "crates/alpha/src/a.rs", &NESTED_KINDS, &[], &NESTED);

        assert_eq!(result, resolved("crates/alpha/src/x.rs", &mut interner));
    }

    #[test]
    fn rust_glob_specifier_leaves_the_mod_declaration_on_the_child_module() {
        let (result, mut interner) =
            resolve("x", "crates/alpha/src/a.rs", &NESTED_KINDS, &[], &NESTED);

        assert_eq!(result, resolved("crates/alpha/src/a/x.rs", &mut interner));
    }

    #[test]
    fn rust_glob_specifier_of_a_parent_path_resolves_from_the_parent_module() {
        let (result, mut interner) = resolve(
            "x::*",
            "crates/alpha/src/a/b.rs",
            &[("x::*", "SuperRelative")],
            &[],
            &[
                "crates/alpha/src/a/b.rs",
                "crates/alpha/src/a/x.rs",
                "crates/alpha/src/x.rs",
            ],
        );

        assert_eq!(result, resolved("crates/alpha/src/a/x.rs", &mut interner));
    }

    #[test]
    fn rust_glob_specifier_of_a_declared_module_uses_the_path_attribute() {
        let (result, mut interner) = resolve(
            "types::*",
            "crates/alpha/src/lib.rs",
            &[("types", "ModDeclaration"), ("types::*", "ModDeclaration")],
            &[("types", "custom.rs")],
            &["crates/alpha/src/lib.rs", "crates/alpha/src/custom.rs"],
        );

        assert_eq!(
            result,
            resolved("crates/alpha/src/custom.rs", &mut interner)
        );
    }

    #[test]
    fn rust_glob_specifier_of_an_unknown_crate_is_external() {
        let (result, _) = resolve(
            "serde::de::*",
            "crates/alpha/src/lib.rs",
            &[("serde::de::*", "ExternCrate")],
            &[],
            &["crates/alpha/src/lib.rs"],
        );

        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "serde".to_string()
            }
        );
    }
}
