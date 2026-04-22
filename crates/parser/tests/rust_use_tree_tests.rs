//! Tests for RustParser — nested use tree flattening (RUST-003).
//!
//! Verifies that `RustParser` correctly flattens nested use trees such as
//! `use foo::{A, bar::{B, C}}` into individual `ImportRecord` entries, handles
//! `self` within use lists, wildcards, and aliased imports inside use lists.

use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

/// Local typed key matching the parser's private `RUST_KIND` constant.
const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

fn parse_rust(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = RustParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

mod rust_use_tree {
    use super::*;

    // -----------------------------------------------------------------------
    // Wildcard imports (use_wildcard)
    // -----------------------------------------------------------------------

    /// `use foo::*` produces one ImportRecord with specifier "foo" and
    /// namespace = Some("*"), kind = ExternCrate.
    #[test]
    fn wildcard_extern_crate() {
        let source = "use foo::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo");
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");
        assert!(imp.names.is_empty());

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "ExternCrate");
    }

    /// `use std::io::*` produces one ImportRecord with specifier "std::io" and
    /// namespace = Some("*"), kind = ExternCrate.
    #[test]
    fn wildcard_multi_segment_extern_crate() {
        let source = "use std::io::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "std::io");
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["std::io"], "ExternCrate");
    }

    /// `use super::*` produces one ImportRecord with specifier "" and
    /// namespace = Some("*"), kind = SuperRelative.
    ///
    /// When the prefix is just the keyword (no path after stripping), the specifier
    /// is the empty string to signal "everything from the parent module".
    #[test]
    fn wildcard_super() {
        let source = "use super::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        // The specifier (possibly empty or "super") should have SuperRelative kind
        assert!(kinds.values().any(|v| v == "SuperRelative"));
    }

    /// `use crate::*` produces one ImportRecord with kind = CrateRelative and
    /// namespace = Some("*").
    #[test]
    fn wildcard_crate() {
        let source = "use crate::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert!(kinds.values().any(|v| v == "CrateRelative"));
    }

    // -----------------------------------------------------------------------
    // Simple use lists (scoped_use_list with flat items)
    // -----------------------------------------------------------------------

    /// `use crate::models::{User, Post}` flattens into 2 ImportRecords:
    /// - specifier "models::User", kind CrateRelative
    /// - specifier "models::Post", kind CrateRelative
    #[test]
    fn crate_relative_flat_list() {
        let source = "use crate::models::{User, Post};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"models::User"));
        assert!(specs.contains(&"models::Post"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["models::User"], "CrateRelative");
        assert_eq!(kinds["models::Post"], "CrateRelative");
    }

    /// `use super::{config, utils::helper}` flattens into 2 ImportRecords:
    /// - specifier "config", kind SuperRelative
    /// - specifier "utils::helper", kind SuperRelative
    #[test]
    fn super_relative_flat_list() {
        let source = "use super::{config, utils::helper};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"config"));
        assert!(specs.contains(&"utils::helper"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["config"], "SuperRelative");
        assert_eq!(kinds["utils::helper"], "SuperRelative");
    }

    /// `use std::collections::{HashMap, BTreeMap}` flattens into 2 ImportRecords:
    /// - specifier "std::collections::HashMap", kind ExternCrate
    /// - specifier "std::collections::BTreeMap", kind ExternCrate
    #[test]
    fn extern_crate_flat_list() {
        let source = "use std::collections::{HashMap, BTreeMap};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"std::collections::HashMap"));
        assert!(specs.contains(&"std::collections::BTreeMap"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["std::collections::HashMap"], "ExternCrate");
        assert_eq!(kinds["std::collections::BTreeMap"], "ExternCrate");
    }

    // -----------------------------------------------------------------------
    // Aliased imports inside use lists
    // -----------------------------------------------------------------------

    /// `use std::collections::{HashMap as HM}` produces one ImportRecord:
    /// - specifier "std::collections::HashMap", kind ExternCrate
    /// - names[0] = { local: "HM", imported: "HashMap" }
    #[test]
    fn extern_crate_list_with_alias() {
        let source = "use std::collections::{HashMap as HM};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);

        let imp = &parsed.imports[0];
        assert_eq!(
            imp.specifier.resolve(&interner),
            "std::collections::HashMap"
        );
        assert_eq!(imp.names.len(), 1);
        assert_eq!(imp.names[0].local.resolve(&interner), "HM");
        assert_eq!(imp.names[0].imported.resolve(&interner), "HashMap");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["std::collections::HashMap"], "ExternCrate");
    }

    /// `use crate::models::{User as U, Post as P}` produces 2 ImportRecords:
    /// - specifier "models::User", names[0] = { local: "U", imported: "User" }
    /// - specifier "models::Post", names[0] = { local: "P", imported: "Post" }
    #[test]
    fn crate_relative_list_with_aliases() {
        let source = "use crate::models::{User as U, Post as P};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let user_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "models::User")
            .expect("missing models::User import");
        assert_eq!(user_imp.names.len(), 1);
        assert_eq!(user_imp.names[0].local.resolve(&interner), "U");
        assert_eq!(user_imp.names[0].imported.resolve(&interner), "User");

        let post_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "models::Post")
            .expect("missing models::Post import");
        assert_eq!(post_imp.names.len(), 1);
        assert_eq!(post_imp.names[0].local.resolve(&interner), "P");
        assert_eq!(post_imp.names[0].imported.resolve(&interner), "Post");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["models::User"], "CrateRelative");
        assert_eq!(kinds["models::Post"], "CrateRelative");
    }

    /// `use std::collections::{HashMap as HM, BTreeMap}` produces 2 ImportRecords,
    /// mixing aliased and non-aliased items in the same list.
    #[test]
    fn list_mixed_alias_and_plain() {
        let source = "use std::collections::{HashMap as HM, BTreeMap};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let hm_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "std::collections::HashMap")
            .expect("missing HashMap import");
        assert_eq!(hm_imp.names.len(), 1);
        assert_eq!(hm_imp.names[0].local.resolve(&interner), "HM");

        let btree_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "std::collections::BTreeMap")
            .expect("missing BTreeMap import");
        assert!(btree_imp.names.is_empty());
    }

    // -----------------------------------------------------------------------
    // use self inside a use list
    // -----------------------------------------------------------------------

    /// `use foo::{self, Bar}` produces 2 ImportRecords:
    /// - specifier "foo", kind ExternCrate (from `self`)
    /// - specifier "foo::Bar", kind ExternCrate
    #[test]
    fn extern_crate_use_self_in_list() {
        let source = "use foo::{self, Bar};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"foo"), "missing 'foo' from self");
        assert!(specs.contains(&"foo::Bar"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "ExternCrate");
        assert_eq!(kinds["foo::Bar"], "ExternCrate");
    }

    /// `use crate::models::{self, User}` produces 2 ImportRecords:
    /// - specifier "models", kind CrateRelative (from `self`)
    /// - specifier "models::User", kind CrateRelative
    #[test]
    fn crate_relative_use_self_in_list() {
        let source = "use crate::models::{self, User};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"models"), "missing 'models' from self");
        assert!(specs.contains(&"models::User"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["models"], "CrateRelative");
        assert_eq!(kinds["models::User"], "CrateRelative");
    }

    // -----------------------------------------------------------------------
    // Deeply nested use trees
    // -----------------------------------------------------------------------

    /// `use std::collections::{HashMap, hash_map::{self, Entry as E}}` produces
    /// 3 ImportRecords:
    /// 1. specifier "std::collections::HashMap", kind ExternCrate
    /// 2. specifier "std::collections::hash_map", kind ExternCrate (from self)
    /// 3. specifier "std::collections::hash_map::Entry", kind ExternCrate,
    ///    names[0] = { local: "E", imported: "Entry" }
    #[test]
    fn deeply_nested_use_tree() {
        let source = "use std::collections::{HashMap, hash_map::{self, Entry as E}};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 3);

        let hash_map_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "std::collections::HashMap")
            .expect("missing HashMap");
        assert!(hash_map_imp.names.is_empty());

        let self_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "std::collections::hash_map")
            .expect("missing hash_map from self");
        assert!(self_imp.names.is_empty());

        let entry_imp = parsed
            .imports
            .iter()
            .find(|i| i.specifier.resolve(&interner) == "std::collections::hash_map::Entry")
            .expect("missing hash_map::Entry");
        assert_eq!(entry_imp.names.len(), 1);
        assert_eq!(entry_imp.names[0].local.resolve(&interner), "E");
        assert_eq!(entry_imp.names[0].imported.resolve(&interner), "Entry");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["std::collections::HashMap"], "ExternCrate");
        assert_eq!(kinds["std::collections::hash_map"], "ExternCrate");
        assert_eq!(kinds["std::collections::hash_map::Entry"], "ExternCrate");
    }

    // -----------------------------------------------------------------------
    // Mixed: nested use tree combined with flat declarations
    // -----------------------------------------------------------------------

    /// A file mixing flat and nested use declarations produces correct total counts
    /// and correct annotations for all specifiers.
    #[test]
    fn mixed_flat_and_nested_use_declarations() {
        let source = r#"
use serde::Serialize;
use std::collections::{HashMap, BTreeMap};
use crate::types::Foo;
"#;
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 4);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"serde::Serialize"));
        assert!(specs.contains(&"std::collections::HashMap"));
        assert!(specs.contains(&"std::collections::BTreeMap"));
        assert!(specs.contains(&"types::Foo"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["serde::Serialize"], "ExternCrate");
        assert_eq!(kinds["std::collections::HashMap"], "ExternCrate");
        assert_eq!(kinds["std::collections::BTreeMap"], "ExternCrate");
        assert_eq!(kinds["types::Foo"], "CrateRelative");
    }

    // -----------------------------------------------------------------------
    // Span preservation
    // -----------------------------------------------------------------------

    /// Each ImportRecord produced from a nested use tree has a non-zero span.
    #[test]
    fn nested_use_tree_records_have_spans() {
        let source = "use std::collections::{HashMap, BTreeMap};";
        let (parsed, _, _) = parse_rust(source);
        for imp in &parsed.imports {
            assert!(
                imp.span.end > imp.span.start,
                "span should be non-empty: {:?}",
                imp.span
            );
        }
    }

    // -----------------------------------------------------------------------
    // is_type_only / is_side_effect invariants
    // -----------------------------------------------------------------------

    /// Records from nested use trees always have is_type_only = false.
    #[test]
    fn nested_list_is_type_only_always_false() {
        let source = "use std::collections::{HashMap, BTreeMap};";
        let (parsed, _, _) = parse_rust(source);
        for imp in &parsed.imports {
            assert!(!imp.is_type_only);
        }
    }

    /// Records from nested use trees always have is_side_effect = false.
    #[test]
    fn nested_list_is_side_effect_always_false() {
        let source = "use std::collections::{HashMap, BTreeMap};";
        let (parsed, _, _) = parse_rust(source);
        for imp in &parsed.imports {
            assert!(!imp.is_side_effect);
        }
    }

    // -----------------------------------------------------------------------
    // Backward compat: previously-passing tests in rust_use_tests.rs that are
    // now CHANGED — nested lists are no longer skipped.
    // -----------------------------------------------------------------------

    /// Confirms that the old "nested_use_list_is_skipped" behavior is now reversed:
    /// `use std::{collections::HashMap, fmt::Write}` DOES produce imports.
    #[test]
    fn nested_use_list_produces_imports() {
        let source = "use std::{collections::HashMap, fmt::Write};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"std::collections::HashMap"));
        assert!(specs.contains(&"std::fmt::Write"));
    }

    /// Confirms wildcard import now produces an ImportRecord (not skipped).
    #[test]
    fn wildcard_import_produces_import() {
        let source = "use std::io::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "std::io");
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");
    }
}
