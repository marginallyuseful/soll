use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

const USES_OF_THE_DECLARED_MODULE: [&str; 6] = [
    "pub mod types;\npub use types::*;\n",
    "pub use types::*;\npub mod types;\n",
    "mod types;\nuse types;\n",
    "mod types;\nuse types::{self, Thing};\n",
    "mod types;\nuse self::types::*;\n",
    "mod types;\npub use types::{*, Thing as Renamed};\n",
];

fn kind_of_types(source: &str) -> Option<String> {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = RustParser::new().parse(source, &path, file_id, &mut interner, &mut diagnostics);
    let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND)?;
    kinds.get("types").cloned()
}

#[test]
fn rust_mod_declaration_keeps_its_kind_when_a_use_path_has_the_same_specifier() {
    let kinds: Vec<(&str, Option<String>)> = USES_OF_THE_DECLARED_MODULE
        .iter()
        .map(|source| (*source, kind_of_types(source)))
        .collect();

    let not_module_declarations: Vec<&(&str, Option<String>)> = kinds
        .iter()
        .filter(|(_, kind)| kind.as_deref() != Some("ModDeclaration"))
        .collect();
    assert!(
        not_module_declarations.is_empty(),
        "{not_module_declarations:?}"
    );
}
