//! Tests for RustMacroUseCollector and RustVisibilityCollector.
//!
//! Verifies:
//! - RustMacroUseCollector detects `#[macro_use] mod foo;` and
//!   `#[macro_use] extern crate bar;`, emitting ImportAction::Add and
//!   rust.kind = "MacroUse" annotations.
//! - RustVisibilityCollector extracts visibility modifiers from items inside
//!   inline module bodies and stores them in rust.nested_visibility.

use std::collections::HashMap;

use filescope_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use filescope_facts::custom::traits::{
    AstContext, AstRequirement, CollectorContext, FactCollector, ImportAction,
};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Parses Rust source with tree-sitter-rust and returns the parse tree.
fn parse_rust(source: &str) -> tree_sitter::Tree {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("tree-sitter-rust grammar must load");
    parser
        .parse(source, None)
        .expect("tree-sitter must return a tree")
}

// ---------------------------------------------------------------------------
// RustMacroUseCollector tests
// ---------------------------------------------------------------------------

mod rust_macro_use {
    use super::*;
    use filescope_facts::custom::rust_macro_use::RustMacroUseCollector;

    fn make_collector() -> RustMacroUseCollector {
        RustMacroUseCollector::new()
    }

    /// Runs the collector on `source`.
    ///
    /// Returns the import actions with specifiers resolved to strings,
    /// the output annotations, and diagnostics.
    fn collect(
        source: &str,
    ) -> (
        HashMap<String, ImportAction>,
        filescope_core::annotations::Annotations,
        DiagnosticBag,
    ) {
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/lib.rs".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);
        let tree = parse_rust(source);
        let ctx = CollectorContext {
            ast: AstContext::Rust { tree: &tree },
            source,
            path: &path,
            file_id,
            imports: &[],
        };
        let output = make_collector().collect(&ctx, &mut interner, &mut diagnostics);

        // Resolve ModuleSpecifier ids to strings so tests can use string keys.
        let actions: HashMap<String, ImportAction> = output
            .import_actions
            .into_iter()
            .map(|(spec, action)| (spec.resolve(&interner).to_owned(), action))
            .collect();

        (actions, output.annotations, diagnostics)
    }

    // --- Trait compliance ---

    #[test]
    fn handles_rust_only() {
        let collector = make_collector();
        assert_eq!(collector.languages(), &[Language::Rust]);
    }

    #[test]
    fn requires_full_ast() {
        let collector = make_collector();
        assert_eq!(collector.ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn name_is_rust_macro_use() {
        let collector = make_collector();
        assert_eq!(collector.name(), "RustMacroUse");
    }

    // --- Returns default for non-Rust AST ---

    #[test]
    fn returns_default_for_typescript_ast() {
        let collector = make_collector();
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/app.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let allocator = oxc_allocator::Allocator::default();
        let ret =
            oxc_parser::Parser::new(&allocator, "const x = 1;", oxc_span::SourceType::ts()).parse();

        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &ret.program,
                is_tsx: false,
            },
            source: "const x = 1;",
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(
            output.import_actions.is_empty(),
            "should produce no actions for TypeScript AST"
        );
        assert!(
            output.annotations.is_empty(),
            "should produce no annotations for TypeScript AST"
        );
    }

    // --- MacroUse detection for mod items ---

    #[test]
    fn detects_macro_use_on_mod_item() {
        let source = "#[macro_use]\nmod macros;\n";
        let (actions, annotations, _) = collect(source);

        assert_eq!(
            actions.len(),
            1,
            "should emit one action for #[macro_use] mod"
        );
        assert!(
            actions.contains_key("macros"),
            "action key should be 'macros'"
        );
        assert!(
            matches!(actions["macros"], ImportAction::Add { .. }),
            "should be ImportAction::Add"
        );

        let kinds: Option<HashMap<String, String>> = annotations.get("rust.kind");
        let kinds = kinds.expect("rust.kind annotation should be present");
        assert_eq!(
            kinds.get("macros").map(String::as_str),
            Some("MacroUse"),
            "rust.kind for 'macros' should be 'MacroUse'"
        );
    }

    #[test]
    fn detects_macro_use_on_extern_crate() {
        let source = "#[macro_use]\nextern crate serde;\n";
        let (actions, annotations, _) = collect(source);

        assert_eq!(
            actions.len(),
            1,
            "should emit one action for #[macro_use] extern crate"
        );
        assert!(
            actions.contains_key("serde"),
            "action key should be 'serde'"
        );
        assert!(
            matches!(actions["serde"], ImportAction::Add { .. }),
            "should be ImportAction::Add"
        );

        let kinds: Option<HashMap<String, String>> = annotations.get("rust.kind");
        let kinds = kinds.expect("rust.kind annotation should be present");
        assert_eq!(
            kinds.get("serde").map(String::as_str),
            Some("MacroUse"),
            "rust.kind for 'serde' should be 'MacroUse'"
        );
    }

    #[test]
    fn detects_multiple_macro_use_items() {
        let source = "#[macro_use]\nmod macros;\n\n#[macro_use]\nextern crate log;\n";
        let (actions, _, _) = collect(source);
        assert_eq!(
            actions.len(),
            2,
            "should emit two actions for two #[macro_use] items"
        );
        assert!(actions.contains_key("macros"));
        assert!(actions.contains_key("log"));
    }

    #[test]
    fn ignores_mod_without_macro_use() {
        let source = "mod utils;\nmod tests;\n";
        let (actions, annotations, _) = collect(source);
        assert!(
            actions.is_empty(),
            "should emit no actions when no #[macro_use] present"
        );
        assert!(
            annotations.is_empty(),
            "should produce no annotations when no #[macro_use] present"
        );
    }

    #[test]
    fn ignores_other_attributes_on_mod() {
        let source = "#[cfg(test)]\nmod tests;\n";
        let (actions, _, _) = collect(source);
        assert!(
            actions.is_empty(),
            "should not emit action for #[cfg(test)] mod"
        );
    }

    #[test]
    fn ignores_inline_mod_with_macro_use() {
        let source = "#[macro_use]\nmod helpers {\n    macro_rules! my_macro { () => {}; }\n}\n";
        let (actions, _, _) = collect(source);
        assert!(
            actions.is_empty(),
            "should not emit action for #[macro_use] on inline mod block"
        );
    }

    #[test]
    fn span_is_non_zero_for_macro_use_mod() {
        let source = "#[macro_use]\nmod macros;\n";
        let (actions, _, _) = collect(source);
        let action = &actions["macros"];
        if let ImportAction::Add { span } = action {
            assert!(span.end > span.start, "span must have positive length");
        } else {
            panic!("expected ImportAction::Add");
        }
    }
}

// ---------------------------------------------------------------------------
// RustVisibilityCollector tests
// ---------------------------------------------------------------------------

mod rust_visibility {
    use super::*;
    use filescope_facts::custom::rust_visibility::{
        RustVisibilityCollector, RUST_NESTED_VISIBILITY_KEY,
    };

    fn make_collector() -> RustVisibilityCollector {
        RustVisibilityCollector::new()
    }

    fn collect(source: &str) -> (filescope_core::annotations::Annotations, DiagnosticBag) {
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/lib.rs".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);
        let tree = parse_rust(source);
        let ctx = CollectorContext {
            ast: AstContext::Rust { tree: &tree },
            source,
            path: &path,
            file_id,
            imports: &[],
        };
        let output = make_collector().collect(&ctx, &mut interner, &mut diagnostics);
        (output.annotations, diagnostics)
    }

    // --- Trait compliance ---

    #[test]
    fn handles_rust_only() {
        let collector = make_collector();
        assert_eq!(collector.languages(), &[Language::Rust]);
    }

    #[test]
    fn requires_full_ast() {
        let collector = make_collector();
        assert_eq!(collector.ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn name_is_rust_visibility() {
        let collector = make_collector();
        assert_eq!(collector.name(), "RustVisibility");
    }

    // --- Returns default for non-Rust AST ---

    #[test]
    fn returns_default_for_typescript_ast() {
        let collector = make_collector();
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/app.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let allocator = oxc_allocator::Allocator::default();
        let ret =
            oxc_parser::Parser::new(&allocator, "const x = 1;", oxc_span::SourceType::ts()).parse();

        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &ret.program,
                is_tsx: false,
            },
            source: "const x = 1;",
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(
            output.annotations.is_empty(),
            "should produce no annotations for TypeScript AST"
        );
    }

    // --- Nested visibility extraction ---

    #[test]
    fn extracts_pub_crate_use_inside_inline_mod() {
        let source = "pub mod outer {\n    pub(crate) use inner::Foo;\n}\n";
        let (annotations, _) = collect(source);
        let vis: Option<HashMap<String, String>> = annotations.get(RUST_NESTED_VISIBILITY_KEY);
        let vis = vis.expect("rust.nested_visibility should be present");
        assert_eq!(
            vis.get("Foo").map(String::as_str),
            Some("pub(crate)"),
            "Foo should have pub(crate) visibility"
        );
    }

    #[test]
    fn extracts_pub_super_mod_inside_inline_mod() {
        let source = "mod outer {\n    pub(super) mod helper;\n}\n";
        let (annotations, _) = collect(source);
        let vis: Option<HashMap<String, String>> = annotations.get(RUST_NESTED_VISIBILITY_KEY);
        let vis = vis.expect("rust.nested_visibility should be present");
        assert_eq!(
            vis.get("helper").map(String::as_str),
            Some("pub(super)"),
            "helper should have pub(super) visibility"
        );
    }

    #[test]
    fn extracts_plain_pub_use_inside_inline_mod() {
        let source = "pub mod api {\n    pub use crate::types::Request;\n}\n";
        let (annotations, _) = collect(source);
        let vis: Option<HashMap<String, String>> = annotations.get(RUST_NESTED_VISIBILITY_KEY);
        let vis = vis.expect("rust.nested_visibility should be present");
        assert_eq!(
            vis.get("Request").map(String::as_str),
            Some("pub"),
            "Request should have pub visibility"
        );
    }

    #[test]
    fn ignores_items_without_visibility_modifier() {
        let source = "mod internal {\n    use std::fmt;\n    mod helper;\n}\n";
        let (annotations, _) = collect(source);
        let vis: Option<HashMap<String, String>> = annotations.get(RUST_NESTED_VISIBILITY_KEY);
        assert!(
            vis.is_none() || vis.unwrap().is_empty(),
            "no visibility annotation should be emitted when no items have explicit visibility"
        );
    }

    #[test]
    fn returns_empty_for_no_inline_mods() {
        let source = "use std::fmt;\nmod external;\n";
        let (annotations, _) = collect(source);
        assert!(
            annotations.is_empty(),
            "should produce no annotations when no inline mod blocks exist"
        );
    }

    #[test]
    fn extracts_multiple_items_inside_inline_mod() {
        let source =
            "pub mod exports {\n    pub use crate::Foo;\n    pub(crate) use crate::Bar;\n    pub mod sub;\n}\n";
        let (annotations, _) = collect(source);
        let vis: Option<HashMap<String, String>> = annotations.get(RUST_NESTED_VISIBILITY_KEY);
        let vis = vis.expect("rust.nested_visibility should be present");
        assert_eq!(
            vis.get("Foo").map(String::as_str),
            Some("pub"),
            "Foo should have pub visibility"
        );
        assert_eq!(
            vis.get("Bar").map(String::as_str),
            Some("pub(crate)"),
            "Bar should have pub(crate) visibility"
        );
        assert_eq!(
            vis.get("sub").map(String::as_str),
            Some("pub"),
            "sub should have pub visibility"
        );
    }
}
