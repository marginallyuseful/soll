use std::collections::{BTreeMap, HashMap};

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
    let path = RootRelativePath::new("src/a.rs".to_string());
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

fn expected(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(specifier, kind)| (specifier.to_string(), kind.to_string()))
        .collect()
}

#[test]
fn a_crate_path_in_an_expression_is_crate_relative() {
    assert_eq!(
        imports_of("pub fn f() -> u32 {\n    crate::b::g()\n}\n"),
        expected(&[("b::g", "CrateRelative")])
    );
}

#[test]
fn a_crate_path_in_a_macro_is_crate_relative() {
    assert_eq!(
        imports_of("#[test]\nfn t() {\n    assert_eq!(crate::b::g(), 1);\n}\n"),
        expected(&[("b::g", "CrateRelative")])
    );
}

#[test]
fn a_crate_path_in_a_type_is_crate_relative() {
    assert_eq!(
        imports_of("pub fn f(_: crate::b::Thing) {}\n"),
        expected(&[("b::Thing", "CrateRelative")])
    );
}

#[test]
fn a_use_of_super_in_a_function_is_super_relative() {
    assert_eq!(
        imports_of("pub fn f() -> u32 {\n    use super::b::g;\n    g()\n}\n"),
        expected(&[("b::g", "SuperRelative")])
    );
}

#[test]
fn a_use_of_super_super_in_an_inline_module_is_super_relative_to_the_file() {
    assert_eq!(
        imports_of("mod tests {\n    use super::super::b::g;\n}\n"),
        expected(&[("b::g", "SuperRelative")])
    );
}

#[test]
fn a_use_of_crate_in_an_inline_module_is_crate_relative() {
    assert_eq!(
        imports_of("mod tests {\n    use crate::b::{g, h};\n}\n"),
        expected(&[("b::g", "CrateRelative"), ("b::h", "CrateRelative")])
    );
}

#[test]
fn a_super_path_in_a_function_is_super_relative() {
    assert_eq!(
        imports_of("pub fn f() -> u32 {\n    super::b::g()\n}\n"),
        expected(&[("b::g", "SuperRelative")])
    );
}

#[test]
fn a_glob_use_of_super_in_an_inline_module_names_nothing() {
    assert_eq!(
        imports_of("mod tests {\n    use super::*;\n}\n"),
        expected(&[])
    );
}

#[test]
fn a_super_path_into_the_same_file_names_nothing() {
    assert_eq!(
        imports_of("pub fn g() {}\nmod tests {\n    fn t() {\n        super::g();\n    }\n}\n"),
        expected(&[])
    );
}

#[test]
fn a_self_path_in_an_inline_module_names_nothing() {
    assert_eq!(
        imports_of("mod m {\n    pub fn g() {}\n    pub fn f() {\n        self::g();\n    }\n}\n"),
        expected(&[])
    );
}

#[test]
fn a_top_level_use_keeps_its_import() {
    assert_eq!(
        imports_of("use crate::b::g;\nuse super::c;\n"),
        expected(&[("b::g", "CrateRelative"), ("c", "SuperRelative")])
    );
}
