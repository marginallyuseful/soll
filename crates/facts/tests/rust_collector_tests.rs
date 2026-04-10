//! Tests for RustCfgCollector and RustTestDetector.
//!
//! Exercises the two Rust fact collectors directly without going through the
//! full extraction pipeline. Each test constructs a tree-sitter parse tree from
//! Rust source, wraps it in AstContext::Rust, builds a CollectorContext, and
//! calls collect().

use filescope_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use filescope_facts::custom::traits::{
    AstContext, AstRequirement, CollectorContext, FactCollector,
};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Parses `source` with tree-sitter-rust and returns the parse tree.
fn parse_rust(source: &str) -> tree_sitter::Tree {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("tree-sitter-rust grammar must load");
    parser
        .parse(source, None)
        .expect("tree-sitter::Parser::parse must return a tree")
}

/// Calls `collect()` on `collector` for the given Rust `source`.
///
/// Returns `(annotations, diagnostics)`. A `RootRelativePath` of `src/lib.rs`
/// is used for all calls.
fn collect_rust(
    collector: &dyn FactCollector,
    source: &str,
) -> (filescope_core::annotations::Annotations, DiagnosticBag) {
    let tree = parse_rust(source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);

    // Parse with RustParser for the imports slice.
    let rust_parser = filescope_parser::RustParser;
    let parsed = filescope_parser::traits::LanguageParser::parse(
        &rust_parser,
        source,
        &path,
        file_id,
        &mut interner,
        &mut diagnostics,
    );

    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source,
        path: &path,
        file_id,
        imports: &parsed.imports,
    };

    let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
    (output.annotations, diagnostics)
}

// ---------------------------------------------------------------------------
// RustCfgCollector tests
// ---------------------------------------------------------------------------

mod rust_cfg_collector {
    use super::*;
    use filescope_facts::custom::rust_cfg::{RustCfgCollector, RUST_CFG_KEY};
    use std::collections::HashMap;

    fn make_collector() -> RustCfgCollector {
        RustCfgCollector::new()
    }

    // --- Trait compliance ---

    #[test]
    fn name_is_rust_cfg() {
        let c = make_collector();
        assert_eq!(c.name(), "RustCfg");
    }

    #[test]
    fn handles_rust_only() {
        let c = make_collector();
        assert_eq!(c.languages(), &[Language::Rust]);
    }

    #[test]
    fn requires_full_ast() {
        let c = make_collector();
        assert_eq!(c.ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn returns_default_for_typescript_ast() {
        let c = make_collector();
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

        let output = c.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(
            output.annotations.is_empty(),
            "should return default for non-Rust AST"
        );
    }

    // --- Block-level cfg(test) inheritance ---

    #[test]
    fn annotates_use_inside_cfg_test_mod() {
        let source = r#"
use std::fmt;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let cfg: Option<HashMap<String, String>> = annotations.get(RUST_CFG_KEY);
        assert!(
            cfg.is_some(),
            "should have rust.cfg annotation for block-level #[cfg(test)]"
        );
        let cfg = cfg.unwrap();

        // Imports inside the cfg(test) mod should be annotated.
        assert!(
            cfg.values().any(|v| v == "test"),
            "at least one import should have cfg = 'test', got: {:?}",
            cfg
        );
    }

    #[test]
    fn does_not_annotate_imports_outside_cfg_test_mod() {
        let source = r#"
use std::fmt;

#[cfg(test)]
mod tests {
    use super::*;
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let cfg: Option<HashMap<String, String>> = annotations.get(RUST_CFG_KEY);
        // std::fmt is outside the cfg(test) block — it should NOT appear in the map.
        if let Some(cfg_map) = cfg {
            // "fmt" is from `use std::fmt` outside the mod — must not be in the map.
            assert!(
                !cfg_map.contains_key("fmt"),
                "imports outside #[cfg(test)] mod should not be annotated"
            );
        }
    }

    #[test]
    fn returns_empty_output_when_no_cfg_test_mod() {
        let source = r#"
use std::fmt;
use std::collections::HashMap;

fn main() {}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        assert!(
            annotations.is_empty(),
            "no #[cfg(test)] mod means no rust.cfg annotation"
        );
    }

    #[test]
    fn does_not_process_file_based_mod_declarations() {
        // `#[cfg(test)] mod tests;` (no body) should not trigger cfg inheritance.
        let source = r#"
#[cfg(test)]
mod tests;
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        assert!(
            annotations.is_empty(),
            "file-based mod with #[cfg(test)] should not produce rust.cfg"
        );
    }

    #[test]
    fn handles_multiple_uses_in_cfg_test_mod() {
        let source = r#"
#[cfg(test)]
mod tests {
    use std::fmt;
    use std::collections::HashMap;
    use super::*;
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let cfg: Option<HashMap<String, String>> = annotations.get(RUST_CFG_KEY);
        assert!(
            cfg.is_some(),
            "should have rust.cfg for multiple uses in block"
        );
        let cfg_map = cfg.unwrap();
        assert!(
            cfg_map.values().all(|v| v == "test"),
            "all inherited entries should have value 'test'"
        );
    }
}

// ---------------------------------------------------------------------------
// RustTestDetector tests
// ---------------------------------------------------------------------------

mod rust_test_detector {
    use super::*;
    use filescope_facts::custom::rust_test::{
        RustTestDetector, RUST_HAS_TEST_MODULE_KEY, RUST_TEST_FN_COUNT_KEY,
    };

    fn make_collector() -> RustTestDetector {
        RustTestDetector::new()
    }

    // --- Trait compliance ---

    #[test]
    fn name_is_rust_test() {
        let c = make_collector();
        assert_eq!(c.name(), "RustTest");
    }

    #[test]
    fn handles_rust_only() {
        let c = make_collector();
        assert_eq!(c.languages(), &[Language::Rust]);
    }

    #[test]
    fn requires_full_ast() {
        let c = make_collector();
        assert_eq!(c.ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn returns_default_for_typescript_ast() {
        let c = make_collector();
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

        let output = c.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(
            output.annotations.is_empty(),
            "should return default for non-Rust AST"
        );
    }

    // --- has_test_module detection ---

    #[test]
    fn detects_cfg_test_mod_block() {
        let source = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert_eq!(add(2, 2), 4);
    }
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let has_test_module: Option<bool> = annotations.get(RUST_HAS_TEST_MODULE_KEY);
        assert_eq!(
            has_test_module,
            Some(true),
            "should detect #[cfg(test)] mod block"
        );
    }

    #[test]
    fn no_test_module_when_no_cfg_test_mod() {
        let source = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        // Neither annotation should be set when there are no test signals.
        assert!(
            annotations.is_empty(),
            "no test signals means empty annotations"
        );
    }

    #[test]
    fn file_based_mod_does_not_count_as_test_module() {
        // `#[cfg(test)] mod tests;` has no body and is NOT a test module block.
        let source = r#"
#[cfg(test)]
mod tests;
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let has_test_module: Option<bool> = annotations.get(RUST_HAS_TEST_MODULE_KEY);
        assert!(
            has_test_module.is_none() || has_test_module == Some(false),
            "file-based mod declaration should not set has_test_module"
        );
    }

    // --- test_fn_count detection ---

    #[test]
    fn counts_test_fns_at_top_level() {
        let source = r#"
#[test]
fn test_one() {}

#[test]
fn test_two() {}

fn not_a_test() {}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let count: Option<u32> = annotations.get(RUST_TEST_FN_COUNT_KEY);
        assert_eq!(count, Some(2), "should count two #[test] functions");
    }

    #[test]
    fn counts_test_fns_inside_cfg_test_mod() {
        let source = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert_eq!(add(2, 2), 4);
    }

    #[test]
    fn it_also_works() {
        assert_eq!(add(1, 1), 2);
    }
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let count: Option<u32> = annotations.get(RUST_TEST_FN_COUNT_KEY);
        assert_eq!(
            count,
            Some(2),
            "should count two #[test] functions inside cfg(test) mod"
        );
    }

    #[test]
    fn zero_test_fns_produces_no_annotation() {
        let source = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }
pub fn sub(a: i32, b: i32) -> i32 { a - b }
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let count: Option<u32> = annotations.get(RUST_TEST_FN_COUNT_KEY);
        assert!(
            count.is_none(),
            "no test functions means no test_fn_count annotation"
        );
    }

    // --- Combined detection ---

    #[test]
    fn detects_both_test_module_and_test_fn_count() {
        let source = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert_eq!(add(2, 2), 4);
    }
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let has_test_module: Option<bool> = annotations.get(RUST_HAS_TEST_MODULE_KEY);
        let count: Option<u32> = annotations.get(RUST_TEST_FN_COUNT_KEY);

        assert_eq!(has_test_module, Some(true));
        assert_eq!(count, Some(1));
    }

    #[test]
    fn counts_test_fns_combined_inside_and_outside_mod() {
        let source = r#"
#[test]
fn standalone_test() {}

#[cfg(test)]
mod tests {
    #[test]
    fn mod_test_one() {}

    #[test]
    fn mod_test_two() {}
}
"#;
        let c = make_collector();
        let (annotations, _) = collect_rust(&c, source);

        let count: Option<u32> = annotations.get(RUST_TEST_FN_COUNT_KEY);
        assert_eq!(
            count,
            Some(3),
            "should count test fns both inside and outside mod blocks"
        );
    }
}
