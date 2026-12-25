use std::path::Path;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::FileFact;

const RUST_OVERSIZED_KEY: AnnotationKey<bool> = AnnotationKey::new("rust.oversized", TypeTag::Bool);

const WORKER_STACK_BYTES: usize = 2 * 1024 * 1024;

fn extract(content: String) -> (Option<FileFact>, DiagnosticBag) {
    std::thread::Builder::new()
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || {
            let mut fs = MemoryFs::new();
            fs.add_file("/project/src/deep.rs", &content);
            let mut interner = Interner::new();
            let mut diagnostics = DiagnosticBag::new();
            let file_id = FileId::new(interner.intern("src/deep.rs"));
            let fact = extract_file_fact(
                Path::new("/project/src/deep.rs"),
                Path::new("/project"),
                file_id,
                &mut interner,
                &fs,
                &mut diagnostics,
                &FactCollectorRegistry::new().with_defaults(),
            );
            (fact, diagnostics)
        })
        .expect("a worker thread")
        .join()
        .expect("the worker thread does not overflow its stack")
}

fn chained_calls(n: usize) -> String {
    format!("fn f(b: B) {{ b{}; }}\n", ".a()".repeat(n))
}

fn sum_of_ones(n: usize) -> String {
    format!("fn f() -> u32 {{ 1{} }}\n", "+1".repeat(n))
}

fn else_if_arms(n: usize) -> String {
    format!(
        "fn f(x: u32) {{ if x == 0 {{}}{} }}\n",
        " else if x == 1 {}".repeat(n)
    )
}

fn token_tree(n: usize) -> String {
    format!("m!({}{});\n", "(".repeat(n), ")".repeat(n))
}

fn nested_mods(n: usize) -> String {
    format!("{}{}\n", "mod a {".repeat(n), "}".repeat(n))
}

fn nested_use_lists(n: usize) -> String {
    format!("use {}c{};\n", "a::{".repeat(n), "}".repeat(n))
}

fn nested_blocks(n: usize) -> String {
    format!("fn f() {{ {}{} }}\n", "{".repeat(n), "}".repeat(n))
}

fn nested_parens(n: usize) -> String {
    format!("fn f() -> u32 {{ {}1{} }}\n", "(".repeat(n), ")".repeat(n))
}

fn nested_arrays(n: usize) -> String {
    format!(
        "fn f() {{ let _ = {}1{}; }}\n",
        "[".repeat(n),
        "]".repeat(n)
    )
}

fn nested_calls(n: usize) -> String {
    format!("fn f() {{ {}1{}; }}\n", "g(".repeat(n), ")".repeat(n))
}

fn unary_not(n: usize) -> String {
    format!("fn f() -> bool {{ {}true }}\n", "!".repeat(n))
}

fn reference_chain(n: usize) -> String {
    format!("fn f() {{ let _ = {}1; }}\n", "&".repeat(n))
}

fn nested_generics(n: usize) -> String {
    format!("type T = {}u8{};\n", "V<".repeat(n), ">".repeat(n))
}

fn try_chain(n: usize) -> String {
    format!("fn f() {{ x{}; }}\n", "?".repeat(n))
}

fn field_chain(n: usize) -> String {
    format!("fn f() {{ x{}; }}\n", ".a".repeat(n))
}

fn cast_chain(n: usize) -> String {
    format!("fn f() {{ 1{}; }}\n", " as u8".repeat(n))
}

fn nested_closures(n: usize) -> String {
    format!("fn f() {{ {}1; }}\n", "|| ".repeat(n))
}

fn nested_fns(n: usize) -> String {
    format!("{}{}\n", "fn f() {".repeat(n), "}".repeat(n))
}

fn nested_macro_rules(n: usize) -> String {
    format!(
        "macro_rules! m {{ () => {{ {}#[test]{} }}; }}\n",
        "{".repeat(n),
        "}".repeat(n)
    )
}

fn nested_matches(n: usize) -> String {
    format!(
        "fn f(x: u32) {{ {}1{} }}\n",
        "match x { _ => ".repeat(n),
        "}".repeat(n)
    )
}

const SHAPES: &[(&str, fn(usize) -> String)] = &[
    ("chained_calls", chained_calls),
    ("sum_of_ones", sum_of_ones),
    ("else_if_arms", else_if_arms),
    ("token_tree", token_tree),
    ("nested_mods", nested_mods),
    ("nested_use_lists", nested_use_lists),
    ("nested_blocks", nested_blocks),
    ("nested_parens", nested_parens),
    ("nested_arrays", nested_arrays),
    ("nested_calls", nested_calls),
    ("unary_not", unary_not),
    ("reference_chain", reference_chain),
    ("nested_generics", nested_generics),
    ("try_chain", try_chain),
    ("field_chain", field_chain),
    ("cast_chain", cast_chain),
    ("nested_closures", nested_closures),
    ("nested_fns", nested_fns),
    ("nested_macro_rules", nested_macro_rules),
    ("nested_matches", nested_matches),
];

fn assert_opaque(name: &str, n: usize, content: String) {
    let size = content.len();
    let (fact, diagnostics) = extract(content);
    let fact = fact.unwrap_or_else(|| panic!("{name} {n}: a fact"));
    assert_eq!(
        fact.annotations.get(&RUST_OVERSIZED_KEY),
        Some(true),
        "{name} {n} ({size} bytes)"
    );
    assert!(
        diagnostics
            .diagnostics()
            .iter()
            .any(|d| d.code == ErrorCode::OversizedFile),
        "{name} {n} ({size} bytes)"
    );
}

fn shape(name: &str) -> fn(usize) -> String {
    SHAPES
        .iter()
        .find(|(shape_name, _)| *shape_name == name)
        .map(|(_, build)| *build)
        .expect("a known shape")
}

macro_rules! deep_shape_tests {
    ($($test:ident => $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                for n in [8_000, 60_000] {
                    assert_opaque($name, n, shape($name)(n));
                }
            }
        )*
    };
}

deep_shape_tests! {
    chained_calls_that_are_too_deep_get_the_oversized_fallback => "chained_calls",
    sums_that_are_too_deep_get_the_oversized_fallback => "sum_of_ones",
    else_if_arms_that_are_too_deep_get_the_oversized_fallback => "else_if_arms",
    token_trees_that_are_too_deep_get_the_oversized_fallback => "token_tree",
    nested_mods_that_are_too_deep_get_the_oversized_fallback => "nested_mods",
    nested_use_lists_that_are_too_deep_get_the_oversized_fallback => "nested_use_lists",
    nested_blocks_that_are_too_deep_get_the_oversized_fallback => "nested_blocks",
    nested_parens_that_are_too_deep_get_the_oversized_fallback => "nested_parens",
    nested_arrays_that_are_too_deep_get_the_oversized_fallback => "nested_arrays",
    nested_calls_that_are_too_deep_get_the_oversized_fallback => "nested_calls",
    unary_not_that_is_too_deep_gets_the_oversized_fallback => "unary_not",
    reference_chains_that_are_too_deep_get_the_oversized_fallback => "reference_chain",
    nested_generics_that_are_too_deep_get_the_oversized_fallback => "nested_generics",
    try_chains_that_are_too_deep_get_the_oversized_fallback => "try_chain",
    field_chains_that_are_too_deep_get_the_oversized_fallback => "field_chain",
    cast_chains_that_are_too_deep_get_the_oversized_fallback => "cast_chain",
    nested_closures_that_are_too_deep_get_the_oversized_fallback => "nested_closures",
    nested_fns_that_are_too_deep_get_the_oversized_fallback => "nested_fns",
    nested_macro_rules_that_are_too_deep_get_the_oversized_fallback => "nested_macro_rules",
    nested_matches_that_are_too_deep_get_the_oversized_fallback => "nested_matches",
}

#[test]
fn a_deep_file_below_the_default_parse_limit_gets_the_oversized_fallback() {
    let content = chained_calls(20_000);
    assert!(content.len() < 100 * 1024, "{}", content.len());
    assert_opaque("chained_calls", 20_000, content);
}

#[test]
fn a_deep_file_of_126_kilobytes_with_3000_chained_calls_gets_the_oversized_fallback() {
    let padding = "x".repeat(126 * 1024 - chained_calls(3_000).len());
    let content = format!("{}// {padding}\n", chained_calls(3_000));
    assert_opaque("chained_calls", 3_000, content);
}

#[test]
fn a_shallow_file_is_parsed_and_not_marked() {
    for (name, build) in SHAPES {
        let (fact, diagnostics) = extract(build(20));
        let fact = fact.unwrap_or_else(|| panic!("{name}: a fact"));
        assert_eq!(fact.annotations.get(&RUST_OVERSIZED_KEY), None, "{name}");
        assert!(diagnostics.is_empty(), "{name}");
    }
}
