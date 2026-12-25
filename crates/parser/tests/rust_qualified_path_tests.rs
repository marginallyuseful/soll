use std::collections::{BTreeMap, BTreeSet, HashMap};

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

fn imports_of(source: &str) -> BTreeMap<String, String> {
    let parser = RustParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap_or_default();
    parsed
        .imports
        .iter()
        .map(|import| {
            let specifier = import.specifier.resolve(&interner).to_owned();
            let kind = kinds.get(&specifier).cloned().unwrap_or_default();
            (specifier, kind)
        })
        .collect()
}

fn crates_named(source: &str) -> BTreeSet<String> {
    imports_of(source)
        .into_iter()
        .filter(|(_, kind)| kind == "ExternCrate")
        .map(|(specifier, _)| specifier)
        .collect()
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn an_expression_path_names_its_first_segment() {
    assert_eq!(
        crates_named("pub fn mode() -> &'static str {\n    corex::MODE\n}\n"),
        names(&["corex"])
    );
}

#[test]
fn a_leading_double_colon_is_skipped_to_the_first_segment() {
    assert_eq!(
        crates_named("pub fn value() -> u32 {\n    ::corex::value()\n}\n"),
        names(&["corex"])
    );
}

#[test]
fn a_type_position_names_its_first_segment() {
    assert_eq!(
        crates_named("pub fn make() -> corex::Thing {\n    todo!()\n}\n"),
        names(&["corex"])
    );
    assert_eq!(
        crates_named("pub struct Holder {\n    inner: Vec<corex::Thing>,\n}\n"),
        names(&["corex"])
    );
}

#[test]
fn a_path_in_a_macro_names_its_first_segment() {
    assert_eq!(
        crates_named("pub fn text() -> String {\n    format!(\"{}\", corex::MODE)\n}\n"),
        names(&["corex"])
    );
    assert_eq!(
        crates_named("pub fn text() -> String {\n    format!(\"{}\", ::corex::MODE)\n}\n"),
        names(&["corex"])
    );
}

#[test]
fn a_use_inside_a_body_names_its_first_segment() {
    assert_eq!(
        crates_named("pub fn mode() -> &'static str {\n    use corex::MODE;\n    MODE\n}\n"),
        names(&["corex"])
    );
    assert_eq!(
        crates_named("#[cfg(test)]\nmod tests {\n    use corex::{MODE, value};\n}\n"),
        names(&["corex"])
    );
}

#[test]
fn a_path_inside_a_nested_module_names_its_first_segment() {
    assert_eq!(
        crates_named(
            "mod helpers {\n    pub fn mode() -> &'static str {\n        corex::MODE\n    }\n}\n"
        ),
        names(&["corex"])
    );
}

#[test]
fn a_repeated_path_gives_one_import() {
    let imports = imports_of("pub fn a() -> u32 {\n    corex::value() + corex::value()\n}\n");
    assert_eq!(imports.len(), 1);
}

#[test]
fn paths_that_start_with_a_keyword_a_type_or_the_standard_library_name_no_crate() {
    let source = "pub fn run() {\n    let _ = crate::a::b();\n    let _ = self::c();\n    let _ = super::d();\n    let _ = Self::e();\n    let _ = Vec::<u8>::new();\n    let _ = Option::<u8>::None;\n    let _ = std::mem::size_of::<u8>();\n    let _ = core::cmp::max(1, 2);\n    let _ = alloc::vec::Vec::<u8>::new();\n    let _ = <u8 as Default>::default();\n}\n";
    assert_eq!(crates_named(source), names(&[]));
}

#[test]
fn a_declared_module_is_not_named_as_a_crate() {
    let source = "mod util;\n\npub fn run() -> u32 {\n    util::go()\n}\n";
    assert_eq!(crates_named(source), names(&[]));
}

#[test]
fn a_use_of_the_crate_keeps_its_import_and_adds_no_second_one() {
    let imports =
        imports_of("use corex::MODE;\n\npub fn mode() -> &'static str {\n    corex::MODE\n}\n");
    assert_eq!(
        imports,
        BTreeMap::from([("corex::MODE".to_string(), "ExternCrate".to_string())])
    );
}

#[test]
fn the_imports_of_the_base_forms_stay() {
    let source = "mod inner;\nuse crate::inner::x;\nuse super::y;\nuse self::z;\nuse corex::{a, b as c};\nuse std::fmt;\nextern crate serde;\n\npub fn run() {}\n";
    let imports = imports_of(source);
    for (specifier, kind) in [
        ("inner", "ModDeclaration"),
        ("inner::x", "CrateRelative"),
        ("y", "SuperRelative"),
        ("z", "SelfRelative"),
        ("corex::a", "ExternCrate"),
        ("corex::b", "ExternCrate"),
        ("std::fmt", "ExternCrate"),
        ("serde", "ExternCrateDecl"),
    ] {
        assert_eq!(
            imports.get(specifier).map(String::as_str),
            Some(kind),
            "{specifier} in {imports:?}"
        );
    }
}

#[test]
fn a_nested_use_list_names_only_the_root_of_the_use() {
    let source = "pub fn run() {\n    use std::{io, fmt::Write};\n    use crate::{dep::helper, other::*};\n    use corex::{inner::X, y};\n    use ::serde::*;\n    use self::{a::b};\n}\n";
    assert_eq!(crates_named(source), names(&["corex", "serde"]));
}

#[test]
fn a_name_bound_by_a_relative_use_is_not_named_as_a_crate() {
    let source = "use crate::dep;\nuse self::util;\nuse super::shared;\n\npub fn run() {\n    dep::helper();\n    util::go();\n    shared::go();\n}\n";
    let imports = imports_of(source);
    assert_eq!(
        imports,
        BTreeMap::from([
            ("dep".to_string(), "CrateRelative".to_string()),
            ("util".to_string(), "SelfRelative".to_string()),
            ("shared".to_string(), "SuperRelative".to_string()),
        ])
    );
}

#[test]
fn a_relative_path_in_a_macro_names_no_crate() {
    let source = "#[test]\nfn check() {\n    assert_eq!(crate::util::x(), super::helper::y());\n    assert!(self::local::z());\n}\n";
    assert_eq!(crates_named(source), names(&[]));
}
