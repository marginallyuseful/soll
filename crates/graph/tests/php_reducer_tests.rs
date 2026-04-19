//! Tests for the PhpReducer specifier reducer and pipeline wiring.
//!
//! Verifies that PhpReducer:
//! - skips non-PHP files
//! - resolves workspace PHP imports from the PhpNamespaceIndex
//! - returns External for unknown (vendor) specifiers
//! - reports the correct name
//!
//! Also verifies that compose_pipeline always includes PhpReducer.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::config::SollConfig;
use soll_core::{category::Language, FileCategory};
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_parser::types::ParsedFile;

/// Construct an empty ParsedFile for use in test fixtures.
///
/// ParsedFile has no Default impl, so this helper builds one with a
/// synthetic FileId and empty collections.
fn empty_parsed_file(file_id: FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
    }
}

use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::reducer::builtins::php::PhpReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::ImportGraph;

/// Build a minimal FactsMap containing a single PHP file with a namespace annotation.
///
/// The file is located at `src/Models/User.php` under root `/p`, with namespace
/// `App\Models`. This produces the index key `App\Models\User`.
fn make_php_facts(interner: &mut Interner) -> FactsMap {
    let rel_path = RootRelativePath::new("src/Models/User.php".to_string());
    let file_id = FileId::from_root_relative(&rel_path, interner);

    let mut annotations = Annotations::new();
    annotations.set("php.namespace", &"App\\Models".to_string());

    let fact = FileFact {
        file_id,
        path: rel_path,
        category: FileCategory::Source(Language::Php),
        content_hash: ContentHash::from_bytes(b"fake"),
        parsed: empty_parsed_file(file_id),
        annotations,
    };

    let mut map = FactsMap::new();
    map.insert(fact);
    map
}

/// Helper: create a minimal ReducerContext for testing.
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

mod php_reducer {
    use super::*;

    // --- Name ---

    #[test]
    fn name_is_php() {
        let reducer = PhpReducer::new();
        assert_eq!(reducer.name(), "Php");
    }

    // --- Extension gating ---

    #[test]
    fn skips_non_php_files() {
        let reducer = PhpReducer::new();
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

        let result =
            reducer.resolve_specifier("App\\Models\\User", Path::new("/p/src/app.ts"), &mut ctx);

        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "PhpReducer must skip non-PHP files"
        );
    }

    #[test]
    fn skips_kotlin_files() {
        let reducer = PhpReducer::new();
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
            "App\\Models\\User",
            Path::new("/p/src/main/kotlin/com/example/App.kt"),
            &mut ctx,
        );

        assert_eq!(result, SpecifierResolution::Skip);
    }

    // --- Workspace resolution ---

    #[test]
    fn resolves_workspace_php_import() {
        let reducer = PhpReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();

        let facts = make_php_facts(&mut interner);

        // Look up the expected file_id before moving interner into ctx.
        let rel = RootRelativePath::new("src/Models/User.php".to_string());
        let expected_file_id = FileId::from_root_relative(&rel, &mut interner);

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
            "App\\Models\\User",
            Path::new("/p/src/Controllers/HomeController.php"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::Resolved {
                file_id: expected_file_id
            },
            "PhpReducer must resolve known namespace-qualified specifiers to file IDs"
        );
    }

    // --- External resolution ---

    #[test]
    fn returns_external_for_unknown_specifier() {
        let reducer = PhpReducer::new();
        let mut graph = ImportGraph::default();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::new(); // empty — no PHP files indexed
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
            "Illuminate\\Support\\Facades\\Route",
            Path::new("/p/routes/web.php"),
            &mut ctx,
        );

        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "Illuminate\\Support\\Facades\\Route".to_string()
            },
            "unknown specifier should yield External, not Unresolved"
        );
    }

    // --- Default trait impl ---

    #[test]
    fn default_constructs_same_as_new() {
        let a = PhpReducer::new();
        let b = PhpReducer::default();
        assert_eq!(a.name(), b.name());
    }
}

mod php_pipeline {
    use super::*;

    /// Builds a [`PluginReducers`] with only the PHP early specifier reducer.
    fn php_plugin_reducers() -> PluginReducers {
        PluginReducers {
            early_specifier_reducers: vec![Box::new(PhpReducer::new())],
            late_specifier_reducers: vec![],
            graph_reducers: vec![],
            enrichment_reducers: vec![],
        }
    }

    #[test]
    fn compose_pipeline_includes_php_reducer_from_plugin() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, php_plugin_reducers());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("Php"),
            "compose_pipeline with Php plugin reducer must include PhpReducer; got: {debug}"
        );
    }

    #[test]
    fn php_reducer_appears_before_exact_match() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, php_plugin_reducers());
        let debug = format!("{:?}", pipeline);
        let php_pos = debug.find("Php").expect("PhpReducer must be in pipeline");
        let exact_pos = debug
            .find("ExactMatch")
            .expect("ExactMatchReducer must be in pipeline");
        assert!(
            php_pos < exact_pos,
            "PhpReducer must appear before ExactMatchReducer in debug output"
        );
    }
}
