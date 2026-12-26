mod common;

use std::collections::{BTreeMap, HashMap};

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_facts::custom::rust_path_refs::{RustPathRefCollector, RUST_PATH_REFS, RUST_TREE_ITEMS};
use soll_facts::custom::traits::{AstContext, CollectorContext};

fn path_refs(source: &str) -> BTreeMap<String, String> {
    collected(source, &RUST_PATH_REFS)
}

fn tree_items(source: &str) -> BTreeMap<String, String> {
    collected(source, &RUST_TREE_ITEMS)
}

fn collected(
    source: &str,
    key: &soll_core::AnnotationKey<HashMap<String, String>>,
) -> BTreeMap<String, String> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("tree-sitter-rust grammar must load");
    let tree = parser.parse(source, None).expect("tree");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/unit.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source,
        path: &path,
        file_id,
        imports: &[],
    };
    let output = collect_for_test(
        &RustPathRefCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    let refs: HashMap<String, String> = output.annotations.get(key).unwrap_or_default();
    refs.into_iter().collect()
}

fn refs(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(path, kind)| (path.to_string(), kind.to_string()))
        .collect()
}

#[test]
fn rust_path_refs_record_a_full_path_in_an_expression() {
    let found = path_refs("fn t() { let x = basec::util::f(); }");

    assert_eq!(found, refs(&[("basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_a_global_path_without_the_leading_separator() {
    let found = path_refs("fn t() { ::basec::util::f(); }");

    assert_eq!(found, refs(&[("basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_a_path_with_a_turbofish() {
    let found = path_refs("fn t() { basec::util::f::<i32>(); }");

    assert_eq!(found, refs(&[("basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_the_paths_in_macro_arguments() {
    let found = path_refs(
        "fn t() {\n    assert_eq!(basec::util::f(), 1);\n    let v = vec![basec::util::g()];\n    \
         println!(\"{}\", basec::other::h());\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::f", "ExternCrate"),
            ("basec::util::g", "ExternCrate"),
            ("basec::other::h", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_record_the_paths_in_a_macro_rules_body_and_skip_a_dollar_crate_path() {
    let found = path_refs(
        "macro_rules! call_it {\n    () => { basec::util::f() };\n    (c) => { $crate::a::f() };\n}",
    );

    assert_eq!(found, refs(&[("basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_crate_self_and_super_paths() {
    let found = path_refs("fn t() { crate::a::f(); self::b::g(); super::c::h(); }");

    assert_eq!(
        found,
        refs(&[
            ("crate::a::f", "CrateRelative"),
            ("self::b::g", "SelfRelative"),
            ("super::c::h", "SuperRelative"),
        ])
    );
}

#[test]
fn rust_path_refs_record_the_paths_in_type_and_trait_positions() {
    let found = path_refs(
        "struct X;\nimpl basec::util::Tr for X {}\nfn f(a: &dyn other::Tr, b: Option<basec::util::U>) {}\n\
         struct S { field: third::Ty }",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::Tr", "ExternCrate"),
            ("other::Tr", "ExternCrate"),
            ("basec::util::U", "ExternCrate"),
            ("third::Ty", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_record_the_trait_of_a_qualified_path() {
    let found = path_refs("fn t() { <X as basec::util::Tr>::f(); }");

    assert_eq!(found, refs(&[("basec::util::Tr", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_the_path_of_an_attribute_and_the_paths_in_a_derive() {
    let found = path_refs(
        "#[basec::util::attr]\nfn marked() {}\n#[derive(Clone, basec::util::Derive)]\nstruct S;",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::attr", "ExternCrate"),
            ("basec::util::Derive", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_skip_a_path_in_the_string_argument_of_an_attribute() {
    let found = path_refs(
        "struct S {\n    #[serde(with = \"basec::util\")]\n    v: i32,\n    #[serde(default = \"crate::a::dflt\")]\n    w: i32,\n}",
    );

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_record_a_path_in_the_arguments_of_a_test_case_attribute() {
    let found = path_refs("#[test_case(basec::util::f() => 1)]\nfn t(x: i32) -> i32 { x }");

    assert_eq!(found, refs(&[("basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_a_crate_name_path_in_a_nested_macro_argument() {
    let found = path_refs(
        "fn t() {\n    assert_eq!(vec![Some(basec::util::f())].len(), 1);\n    \
         println!(\"{}\", Some(basec::other::h()).is_some());\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::f", "ExternCrate"),
            ("basec::other::h", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_skip_text_in_a_macro_that_only_looks_like_a_path() {
    let found = path_refs(
        "fn t(s: S) {\n    assert_eq!(\"basec::util::f\", s.basec);\n    let basec = 1;\n    assert_eq!(basec, 1);\n    \
         assert_eq!(s.basec::util, 1);\n    assert_eq!(Vec::<u8>::new().len(), std::mem::size_of::<u8>());\n    \
         assert_eq!($crate::a::f(), 1);\n    assert_eq!(Color::Red, Self::new());\n}",
    );

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_record_a_use_declaration_inside_a_function_body() {
    let found = path_refs(
        "fn t() {\n    use crate::helper::h;\n    use crate::{a::f, b::g as gg};\n    use crate::c::*;\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("crate::helper::h", "CrateRelative"),
            ("crate::a::f", "CrateRelative"),
            ("crate::b::g", "CrateRelative"),
            ("crate::c", "CrateRelative"),
        ])
    );
}

#[test]
fn rust_path_refs_record_a_use_declaration_inside_an_inline_module() {
    let found = path_refs(
        "#[cfg(test)]\nmod tests {\n    use crate::helper::h;\n    use super::*;\n    use basec::util::f;\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("crate::helper::h", "CrateRelative"),
            ("basec::util::f", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_leave_a_top_level_use_declaration_to_the_parser() {
    let found = path_refs("use crate::helper::h;\nuse basec::util::f;\nfn t() {}");

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_count_the_super_steps_from_the_file_module() {
    let found = path_refs(
        "mod tests {\n    fn a() { super::a::f(); }\n    fn b() { super::super::b::g(); }\n    \
         fn c() { self::c::h(); }\n    mod deeper {\n        fn d() { super::super::super::d::i(); }\n    }\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("super::b::g", "SuperRelative"),
            ("super::d::i", "SuperRelative"),
        ])
    );
}

#[test]
fn rust_path_refs_skip_standard_library_primitive_type_and_type_paths() {
    let found = path_refs(
        "fn t<T: Default>() {\n    let _ = std::collections::HashMap::<u8, u8>::new();\n    \
         let _ = core::mem::size_of::<u8>();\n    let _ = alloc::vec::Vec::<u8>::new();\n    \
         let _ = Vec::<u8>::new();\n    let _ = u32::MAX;\n    let _ = f64::from(1u8);\n    \
         let _ = Option::Some(1);\n    let _ = T::default();\n    let _ = Self::new();\n    \
         let _ = Color::Red;\n}",
    );

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_skip_a_local_variable_and_a_method_call() {
    let found = path_refs(
        "fn t() {\n    let basec = 1;\n    let util = basec + 1;\n    let v = (0..util).collect::<Vec<_>>();\n    \
         let n = v.len();\n}",
    );

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_are_empty_for_a_file_without_paths() {
    let found = path_refs("fn t() {}");

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_record_the_binary_of_an_env_macro() {
    let found = path_refs("fn t() { let p = env!(\"CARGO_BIN_EXE_alpha\"); }");

    assert_eq!(found, refs(&[("CARGO_BIN_EXE_alpha", "BinExe")]));
}

#[test]
fn rust_path_refs_record_the_binary_of_an_option_env_macro() {
    let found = path_refs("fn t() { let p = option_env!(\"CARGO_BIN_EXE_alpha\"); }");

    assert_eq!(found, refs(&[("CARGO_BIN_EXE_alpha", "BinExe")]));
}

#[test]
fn rust_path_refs_record_the_binary_of_an_env_macro_in_the_argument_of_a_macro() {
    let found = path_refs(
        "fn t() { assert!(std::process::Command::new(env!(\"CARGO_BIN_EXE_my-tool\")).status().is_ok()); }",
    );

    assert_eq!(found, refs(&[("CARGO_BIN_EXE_my-tool", "BinExe")]));
}

#[test]
fn rust_path_refs_record_the_binary_of_an_env_macro_in_a_macro_rules_body() {
    let found = path_refs(
        "macro_rules! exe { () => { env!(\"CARGO_BIN_EXE_alpha\") }; }\nfn t() { let _ = exe!(); }",
    );

    assert_eq!(found, refs(&[("CARGO_BIN_EXE_alpha", "BinExe")]));
}

#[test]
fn rust_path_refs_record_no_binary_for_other_env_macros_or_strings() {
    let found = path_refs(
        "fn t() {\n    let a = env!(\"CARGO_MANIFEST_DIR\");\n    let b = \"alpha\";\n    \
         let c = option_env!(\"CARGO_BIN_NAME\");\n    let d = \"CARGO_BIN_EXE_\";\n}\n",
    );

    assert_eq!(found, refs(&[]));
}

#[test]
fn rust_path_refs_join_the_prefixes_of_nested_use_lists_in_a_function_body() {
    let found = path_refs("fn t() { use basec::{util::{f, g::h}, other::*}; }");

    assert_eq!(
        found,
        refs(&[
            ("basec::util::f", "ExternCrate"),
            ("basec::util::g::h", "ExternCrate"),
            ("basec::other", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_record_the_path_after_a_bracketed_type() {
    let found = path_refs("fn t() { <T>::a::b(); let _: Vec<basec::util::T> = <T>::x::y(); }");

    assert_eq!(found, refs(&[("basec::util::T", "ExternCrate")]));
}

#[test]
fn rust_tree_items_record_file_modules_nested_modules_and_item_macro_calls() {
    let found = tree_items(
        "mod a;\nmod inline {\n    mod b;\n    m! {}\n}\nd!();\ncfg_if::cfg_if! {}\nfn f() {\n    println!();\n    mod c;\n}\n",
    );

    assert_eq!(
        found,
        refs(&[
            ("Mod:a", "Mod"),
            ("Nested:b", "Mod"),
            ("Nested:c", "Mod"),
            ("Item:m", "Macro"),
            ("Item:d", "Macro"),
            ("Item:cfg_if", "Macro"),
        ])
    );
}

#[test]
fn rust_tree_items_are_empty_for_a_file_without_modules_or_item_macros() {
    let found = tree_items("fn f() {\n    println!(\"{}\", vec![1].len());\n}\n");

    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn rust_tree_items_record_a_module_in_a_block_and_in_a_function_body_as_nested() {
    let found = tree_items(
        "const _: () = {\n    mod a;\n};\nfn f() {\n    mod b;\n}\nmod c {\n    fn g() {\n        mod d;\n    }\n}\n",
    );

    let keys: Vec<&str> = found.keys().map(String::as_str).collect();
    assert_eq!(keys, ["Nested:a", "Nested:b", "Nested:d"]);
}

#[test]
fn rust_tree_items_record_an_attribute_that_is_not_built_in() {
    let found = tree_items(
        "#[declare_x]\nstruct A;\n#[a::b(\"c, d\")]\nfn f() {}\n#[cfg_attr(unix, cfg_attr(unix, e))]\nstruct B;\nmod m {\n    #[tokio::test]\n    async fn t() {}\n}\n",
    );

    let keys: Vec<&str> = found.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["Attr:a::b", "Attr:declare_x", "Attr:e", "Attr:tokio::test"]
    );
}

#[test]
fn rust_tree_items_ignore_built_in_attributes_and_tool_attributes() {
    let found = tree_items(
        "#![allow(unused)]\n#[derive(Debug)]\n#[repr(C)]\n#[cfg(test)]\n#[cfg_attr(unix, doc = \"a, b\")]\n#[cfg_attr(unix, path = \"x.rs\")]\n#[rustfmt::skip]\n#[clippy::needless_range_loop]\n#[inline]\n#[must_use]\n#[test]\nfn f() {}\n",
    );

    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn rust_path_refs_record_the_paths_in_each_form_of_a_repetition() {
    let found = path_refs(
        "macro_rules! m {\n    ($($x:expr),*) => {\n        $( a::one(); )*\n        $( b::two() ),+;\n        \
         $( c::three(); )?\n        $( $( d::four(); )* )*\n        { $( e::five() ),* }\n        \
         $( #[derive(g::Six)] struct S; )*\n    };\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("a::one", "ExternCrate"),
            ("b::two", "ExternCrate"),
            ("c::three", "ExternCrate"),
            ("d::four", "ExternCrate"),
            ("e::five", "ExternCrate"),
            ("g::Six", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_record_a_path_with_a_leading_double_colon_in_a_macro() {
    let found = path_refs(
        "fn t() {\n    assert_eq!(::basec::util::f(), 1);\n}\nmacro_rules! c {\n    () => { ::basec::util::g() };\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::f", "ExternCrate"),
            ("basec::util::g", "ExternCrate"),
        ])
    );
}

#[test]
fn rust_path_refs_skip_a_crate_name_after_a_path_prefix_in_a_macro() {
    let found = path_refs(
        "fn t() {\n    assert_eq!(other::basec::util::f(), <S>::basec::util::f());\n}\n\
         macro_rules! c {\n    ($name:ident) => { $crate::basec::util::f() + $name::basec::util::f() };\n}",
    );

    assert_eq!(found, refs(&[("other::basec::util::f", "ExternCrate")]));
}

#[test]
fn rust_path_refs_record_a_path_with_a_comment_between_segments_in_a_macro() {
    let found = path_refs(
        "fn t() {\n    assert_eq!(basec /* c */ :: util :: f(), 1);\n    \
         assert_eq!(basec::\n        // c\n        util::g(), 1);\n}",
    );

    assert_eq!(
        found,
        refs(&[
            ("basec::util::f", "ExternCrate"),
            ("basec::util::g", "ExternCrate"),
        ])
    );
}

fn collect_seconds(levels: usize) -> f64 {
    let source = format!("{}{}\n", "mod a {".repeat(levels), "}".repeat(levels));
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("tree-sitter-rust grammar must load");
    let tree = parser.parse(&source, None).expect("tree");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/unit.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source: &source,
        path: &path,
        file_id,
        imports: &[],
    };
    (0..3)
        .map(|_| {
            let start = std::time::Instant::now();
            let output = collect_for_test(
                &RustPathRefCollector::new(),
                &ctx,
                &mut interner,
                &mut diagnostics,
            );
            let seconds = start.elapsed().as_secs_f64();
            drop(output);
            seconds
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn rust_tree_items_grow_linearly_with_the_nesting_depth_of_modules() {
    let small = collect_seconds(500);
    let large = collect_seconds(4_000);

    assert!(
        large < small * 24.0,
        "8 times the depth took {:.1} times as long ({small:.6} s, {large:.6} s)",
        large / small
    );
}

#[test]
fn rust_path_refs_record_a_crate_path_of_a_use_in_an_item_macro_with_a_macro_kind() {
    let found = path_refs("wrap! {\n    use crate::hub::L;\n    use self::inner::M;\n}\n");
    assert_eq!(
        found,
        refs(&[
            ("crate::hub::L", "MacroCrateRelative"),
            ("self::inner::M", "MacroSelfRelative"),
        ])
    );
}

#[test]
fn rust_path_refs_record_no_macro_kind_for_an_argument_that_is_not_an_item_list() {
    let found = path_refs("fn t() {\n    assert_eq!(crate::a::f(), 3);\n}\n");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn rust_path_refs_record_a_use_in_an_item_macro_inside_an_item_macro() {
    let found = path_refs("outer! {\n    inner! {\n        use crate::hub::L;\n    }\n}\n");
    assert_eq!(found, refs(&[("crate::hub::L", "MacroCrateRelative")]));
}

#[test]
fn rust_path_refs_stop_at_the_depth_limit_of_nested_item_macros() {
    let mut source = String::new();
    for _ in 0..40 {
        source.push_str("m! {\n");
    }
    source.push_str("use crate::hub::L;\n");
    for _ in 0..40 {
        source.push_str("}\n");
    }
    let found = path_refs(&source);
    assert!(found.len() <= 1, "{found:?}");
}
