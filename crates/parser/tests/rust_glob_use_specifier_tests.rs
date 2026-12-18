use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::types::ExportKind;
use soll_parser::RustParser;

const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

const RUST_VISIBILITY: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.visibility", TypeTag::HashMapStringString);

struct Parsed {
    specifiers: Vec<String>,
    wildcard_sources: Vec<String>,
    kinds: HashMap<String, String>,
    visibility: HashMap<String, String>,
}

fn parse(source: &str) -> Parsed {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/a.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = RustParser::new().parse(source, &path, file_id, &mut interner, &mut diagnostics);
    Parsed {
        specifiers: parsed
            .imports
            .iter()
            .map(|import| import.specifier.resolve(&interner).to_string())
            .collect(),
        wildcard_sources: parsed
            .exports
            .iter()
            .filter_map(|export| match &export.kind {
                ExportKind::ReExportWildcard { source } => {
                    Some(source.resolve(&interner).to_string())
                }
                _ => None,
            })
            .collect(),
        kinds: parsed.annotations.get(&RUST_KIND).unwrap_or_default(),
        visibility: parsed.annotations.get(&RUST_VISIBILITY).unwrap_or_default(),
    }
}

fn kind<'a>(parsed: &'a Parsed, specifier: &str) -> Option<&'a str> {
    parsed.kinds.get(specifier).map(String::as_str)
}

#[test]
fn rust_glob_use_of_a_crate_module_and_a_mod_declaration_have_two_specifiers() {
    for source in ["mod x;\nuse crate::x::*;\n", "use crate::x::*;\nmod x;\n"] {
        let parsed = parse(source);

        let mut specifiers = parsed.specifiers.clone();
        specifiers.sort();
        assert_eq!(specifiers, ["x", "x::*"], "{source}");
        assert_eq!(kind(&parsed, "x"), Some("ModDeclaration"), "{source}");
        assert_eq!(kind(&parsed, "x::*"), Some("CrateRelative"), "{source}");
    }
}

#[test]
fn rust_glob_use_of_a_parent_module_and_a_mod_declaration_have_two_specifiers() {
    let parsed = parse("mod x;\nuse super::x::*;\n");

    assert_eq!(kind(&parsed, "x"), Some("ModDeclaration"));
    assert_eq!(kind(&parsed, "x::*"), Some("SuperRelative"));
}

#[test]
fn rust_glob_use_of_the_declared_module_has_the_kind_of_the_declaration() {
    for source in [
        "mod types;\nuse types::*;\n",
        "use types::*;\nmod types;\n",
        "mod types;\nuse self::types::*;\n",
        "use self::types::*;\nmod types;\n",
        "mod types;\nuse types::{*, Thing as Renamed};\n",
    ] {
        let parsed = parse(source);

        assert_eq!(kind(&parsed, "types"), Some("ModDeclaration"), "{source}");
        assert_eq!(
            kind(&parsed, "types::*"),
            Some("ModDeclaration"),
            "{source}"
        );
    }
}

#[test]
fn rust_glob_use_without_a_mod_declaration_keeps_the_kind_of_its_path() {
    let parsed = parse(
        "use serde::*;\nuse std::io::*;\nuse self::child::*;\nuse crate::a::b::*;\nuse types::inner::*;\nmod types;\n",
    );

    assert_eq!(kind(&parsed, "serde::*"), Some("ExternCrate"));
    assert_eq!(kind(&parsed, "std::io::*"), Some("ExternCrate"));
    assert_eq!(kind(&parsed, "child::*"), Some("SelfRelative"));
    assert_eq!(kind(&parsed, "a::b::*"), Some("CrateRelative"));
    assert_eq!(kind(&parsed, "types::inner::*"), Some("ExternCrate"));
    assert_eq!(kind(&parsed, "serde"), None);
    assert_eq!(kind(&parsed, "std::io"), None);
}

#[test]
fn rust_glob_use_in_a_use_list_has_the_glob_specifier() {
    let parsed = parse("use crate::x::{*, y::*, Thing};\n");

    assert_eq!(parsed.specifiers, ["x::*", "x::y::*", "x::Thing"]);
    assert_eq!(kind(&parsed, "x::*"), Some("CrateRelative"));
    assert_eq!(kind(&parsed, "x::y::*"), Some("CrateRelative"));
}

#[test]
fn rust_glob_reexport_has_the_specifier_of_its_import() {
    let parsed = parse("mod x;\npub use crate::x::*;\n");

    assert_eq!(parsed.wildcard_sources, ["x::*"]);
    assert_eq!(
        parsed.visibility.get("x::*").map(String::as_str),
        Some("pub")
    );
    assert_eq!(parsed.visibility.get("x"), None);
}

#[test]
fn rust_glob_use_of_a_bare_keyword_keeps_the_empty_specifier() {
    for (source, expected) in [
        ("use super::*;\n", "SuperRelative"),
        ("use crate::*;\n", "CrateRelative"),
    ] {
        let parsed = parse(source);

        assert_eq!(parsed.specifiers, [""], "{source}");
        assert_eq!(kind(&parsed, ""), Some(expected), "{source}");
    }
}
