//! Tests for RustCfgCollector and RustTestDetector.
//!
//! Exercises the two Rust fact collectors directly without going through the
//! full extraction pipeline. Each test constructs a tree-sitter parse tree from
//! Rust source, wraps it in AstContext::Rust, builds a CollectorContext, and
//! calls collect().
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext, FactCollector};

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
) -> (soll_core::annotations::Annotations, DiagnosticBag) {
    let tree = parse_rust(source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);

    // Parse with RustParser for the imports slice.
    let rust_parser = soll_parser::RustParser;
    let parsed = soll_parser::traits::LanguageParser::parse(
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

    let output = collect_for_test(collector, &ctx, &mut interner, &mut diagnostics);
    (output.annotations, diagnostics)
}

// ---------------------------------------------------------------------------
// RustCfgCollector tests
// ---------------------------------------------------------------------------

mod rust_cfg_collector {
    use super::*;
    use soll_facts::custom::rust_cfg::{RustCfgCollector, RUST_CFG};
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

        let output = collect_for_test(&c, &ctx, &mut interner, &mut diagnostics);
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

        let cfg: Option<HashMap<String, String>> = annotations.get(&RUST_CFG);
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

        let cfg: Option<HashMap<String, String>> = annotations.get(&RUST_CFG);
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

        let cfg: Option<HashMap<String, String>> = annotations.get(&RUST_CFG);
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
    use soll_facts::custom::rust_test::{
        RustTestDetector, RUST_HAS_TEST_MODULE, RUST_TEST_FN_COUNT,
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

        let output = collect_for_test(&c, &ctx, &mut interner, &mut diagnostics);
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

        let has_test_module: Option<bool> = annotations.get(&RUST_HAS_TEST_MODULE);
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

        let has_test_module: Option<bool> = annotations.get(&RUST_HAS_TEST_MODULE);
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

        let count: Option<u32> = annotations.get(&RUST_TEST_FN_COUNT);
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

        let count: Option<u32> = annotations.get(&RUST_TEST_FN_COUNT);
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

        let count: Option<u32> = annotations.get(&RUST_TEST_FN_COUNT);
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

        let has_test_module: Option<bool> = annotations.get(&RUST_HAS_TEST_MODULE);
        let count: Option<u32> = annotations.get(&RUST_TEST_FN_COUNT);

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

        let count: Option<u32> = annotations.get(&RUST_TEST_FN_COUNT);
        assert_eq!(
            count,
            Some(3),
            "should count test fns both inside and outside mod blocks"
        );
    }

    // --- macro-generated tests ---

    const MACRO_TEST_COUNT: soll_core::AnnotationKey<u32> =
        soll_core::AnnotationKey::new("rust.macro_test_count", soll_core::TypeTag::U32);
    const TEST_MACRO_DEFS: soll_core::AnnotationKey<Vec<String>> =
        soll_core::AnnotationKey::new("rust.test_macro_defs", soll_core::TypeTag::VecString);
    const ITEM_MACRO_CALLS: soll_core::AnnotationKey<Vec<String>> =
        soll_core::AnnotationKey::new("rust.item_macro_calls", soll_core::TypeTag::VecString);

    #[test]
    fn counts_test_attribute_in_macro_rules_body_and_names_the_macro() {
        let source = "macro_rules! gen {\n    ($n:ident) => {\n        #[test]\n        fn $n() {}\n    };\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(annotations.get(&MACRO_TEST_COUNT), Some(1));
        assert_eq!(
            annotations.get(&TEST_MACRO_DEFS),
            Some(vec!["gen".to_string()])
        );
    }

    #[test]
    fn counts_test_attribute_inside_macro_repetition() {
        let source = "macro_rules! gen_all {\n    ($($n:ident),*) => {\n        $(\n            #[test]\n            fn $n() {}\n        )*\n    };\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(annotations.get(&MACRO_TEST_COUNT), Some(1));
        assert_eq!(
            annotations.get(&TEST_MACRO_DEFS),
            Some(vec!["gen_all".to_string()])
        );
    }

    #[test]
    fn counts_test_attribute_in_macro_invocation_tokens() {
        let source = "proptest! {\n    #[test]\n    fn bounded(x in 0..5u8) {\n        assert!(x < 5);\n    }\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(annotations.get(&MACRO_TEST_COUNT), Some(1));
        assert_eq!(annotations.get(&TEST_MACRO_DEFS), None);
    }

    #[test]
    fn counts_test_attribute_in_scoped_macro_invocation_tokens() {
        let source = "proptest::proptest! {\n    #[test]\n    fn bounded(x in 0..5u8) {}\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(annotations.get(&MACRO_TEST_COUNT), Some(1));
    }

    #[test]
    fn records_names_of_item_level_macro_invocations_only() {
        let source = "gen!(first);\nmod inner {\n    crate::other::gen_more!(second);\n}\nfn body() {\n    println!(\"x\");\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(
            annotations.get(&ITEM_MACRO_CALLS),
            Some(vec!["gen".to_string(), "gen_more".to_string()])
        );
    }

    #[test]
    fn macro_without_test_attribute_sets_no_test_signal() {
        let source = "macro_rules! twice {\n    ($e:expr) => {\n        $e + $e\n    };\n}\n\nthread_local! {\n    static VALUE: u8 = 1;\n}\n";
        let (annotations, _) = collect_rust(&make_collector(), source);

        assert_eq!(annotations.get(&MACRO_TEST_COUNT), None);
        assert_eq!(annotations.get(&TEST_MACRO_DEFS), None);
        assert_eq!(annotations.get(&RUST_HAS_TEST_MODULE), None);
        assert_eq!(annotations.get(&RUST_TEST_FN_COUNT), None);
    }

    const TEST_ATTRIBUTES: [&str; 18] = [
        "#[tokio::test]",
        "#[tokio::test(flavor = \"multi_thread\")]",
        "#[::tokio::test]",
        "#[async_std::test]",
        "#[rstest]",
        "#[rstest::rstest]",
        "#[rstest(a, b)]",
        "#[test_case(1, 2)]",
        "#[test_case::test_case(1)]",
        "#[test_case(1 ; \"named\")]",
        "#[cfg_attr(test, tokio::test)]",
        "#[cfg_attr(test, test)]",
        "#[cfg_attr(all(test, unix), tokio::test(flavor = \"multi_thread\"))]",
        "#[cfg_attr(feature = \"a,b\", allow(unused), rstest)]",
        "#[cfg_attr(unix, cfg_attr(test, rstest))]",
        "#[wasm_bindgen_test]",
        "#[wasm_bindgen_test::wasm_bindgen_test]",
        "#[wasm_bindgen_test(async)]",
    ];

    const OTHER_ATTRIBUTES: [&str; 17] = [
        "#[cfg(test)]",
        "#[contest]",
        "#[test_cases]",
        "#[rstest_helper]",
        "#[should_panic]",
        "#[derive(Debug)]",
        "#[tokio::main]",
        "#[my::tester]",
        "#[ignore]",
        "#[cfg_attr(test, derive(Debug))]",
        "#[cfg_attr(test, allow(dead_code))]",
        "#[cfg_attr(feature = \"test\", inline)]",
        "#[cfg_attr(test, should_panic)]",
        "#[cfg_attr(test)]",
        "#[cfg_attr(all(test, unix), cfg_attr(test, derive(Clone)))]",
        "#[wasm_bindgen_testing]",
        "#[wasm_bindgen]",
    ];

    #[test]
    fn counts_function_with_a_test_attribute_path() {
        for attribute in TEST_ATTRIBUTES {
            let source = format!("{attribute}\nasync fn runs() {{}}\n");
            let (annotations, _) = collect_rust(&make_collector(), &source);

            assert_eq!(
                annotations.get(&RUST_TEST_FN_COUNT),
                Some(1),
                "{attribute} not counted"
            );
        }
    }

    #[test]
    fn counts_test_attribute_path_in_macro_rules_body() {
        for attribute in TEST_ATTRIBUTES {
            let source = format!(
                "macro_rules! gen {{\n    ($n:ident) => {{\n        {attribute}\n        fn $n() {{}}\n    }};\n}}\n"
            );
            let (annotations, _) = collect_rust(&make_collector(), &source);

            assert_eq!(
                annotations.get(&MACRO_TEST_COUNT),
                Some(1),
                "{attribute} not counted"
            );
            assert_eq!(
                annotations.get(&TEST_MACRO_DEFS),
                Some(vec!["gen".to_string()]),
                "{attribute} did not name the macro"
            );
        }
    }

    #[test]
    fn counts_test_attribute_path_in_macro_invocation_tokens() {
        for attribute in TEST_ATTRIBUTES {
            let source = format!("cases! {{\n    {attribute}\n    fn runs() {{}}\n}}\n");
            let (annotations, _) = collect_rust(&make_collector(), &source);

            assert_eq!(
                annotations.get(&MACRO_TEST_COUNT),
                Some(1),
                "{attribute} not counted"
            );
        }
    }

    #[test]
    fn other_attributes_set_no_test_signal() {
        for attribute in OTHER_ATTRIBUTES {
            let plain = format!("{attribute}\nfn runs() {{}}\n");
            let in_macro = format!(
                "macro_rules! gen {{\n    ($n:ident) => {{\n        {attribute}\n        fn $n() {{}}\n    }};\n}}\n"
            );
            for source in [plain, in_macro] {
                let (annotations, _) = collect_rust(&make_collector(), &source);

                assert_eq!(annotations.get(&RUST_TEST_FN_COUNT), None, "{attribute}");
                assert_eq!(annotations.get(&MACRO_TEST_COUNT), None, "{attribute}");
                assert_eq!(annotations.get(&TEST_MACRO_DEFS), None, "{attribute}");
            }
        }
    }

    #[test]
    fn plain_source_still_emits_no_annotation() {
        let (annotations, _) = collect_rust(&make_collector(), "pub fn plain() {}\n");

        assert!(annotations.is_empty());
    }
}
