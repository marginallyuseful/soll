//! Tests for RustParser — attribute annotations (RUST-005).
//!
//! Verifies that `RustParser` correctly extracts:
//! - `#[cfg(...)]` conditions on use/mod items as `rust.cfg` annotation.
//! - `#[path = "..."]` overrides on mod items as `rust.path_override` annotation.
//! - Visibility modifiers (`pub`, `pub(crate)`, `pub(super)`, `pub(in path)`) as
//!   `rust.visibility` annotation.
//! - `include!("...")` macro invocations as informational `ProvisionAvailable` diagnostics.

use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::{ParsedFile, RustParser};

/// Local typed key matching the parser's private `RUST_CFG` constant.
const RUST_CFG: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.cfg", TypeTag::HashMapStringString);

/// Local typed key matching the parser's private `RUST_PATH_OVERRIDE` constant.
const RUST_PATH_OVERRIDE: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.path_override", TypeTag::HashMapStringVecString);

/// Local typed key matching the parser's private `RUST_VISIBILITY` constant.
const RUST_VISIBILITY: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.visibility", TypeTag::HashMapStringString);

fn parse_rust(source: &str) -> (ParsedFile, Interner, DiagnosticBag) {
    let parser = RustParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

mod rust_attr {
    use super::*;

    // -----------------------------------------------------------------------
    // #[cfg(...)] on mod items
    // -----------------------------------------------------------------------

    /// `#[cfg(test)]` before `mod tests;` emits rust.cfg["tests"] = "test".
    #[test]
    fn cfg_test_on_mod_declaration() {
        let source = "#[cfg(test)]\nmod tests;";
        let (parsed, interner, _) = parse_rust(source);

        // ImportRecord for the mod is still emitted.
        assert_eq!(
            parsed.imports.len(),
            1,
            "expected one import for mod tests;"
        );
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "tests");

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(
            cfg.get("tests").map(String::as_str),
            Some("test"),
            "rust.cfg[\"tests\"] must equal \"test\""
        );
    }

    /// `#[cfg(feature = "serde")]` before `use serde::Serialize;` emits
    /// rust.cfg["serde::Serialize"] = "feature = \"serde\"".
    #[test]
    fn cfg_feature_on_use_declaration() {
        let source = r#"#[cfg(feature = "serde")]
use serde::Serialize;"#;
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "serde::Serialize"
        );

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(
            cfg.get("serde::Serialize").map(String::as_str),
            Some(r#"feature = "serde""#),
            "rust.cfg[\"serde::Serialize\"] must capture the full cfg condition"
        );
    }

    /// `#[cfg(not(test))]` before `use foo::Bar;` emits rust.cfg["foo::Bar"] = "not(test)".
    #[test]
    fn cfg_not_test_on_use_declaration() {
        let source = "#[cfg(not(test))]\nuse foo::Bar;";
        let (parsed, _interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(
            cfg.get("foo::Bar").map(String::as_str),
            Some("not(test)"),
            "rust.cfg must capture compound cfg conditions"
        );
    }

    /// Multiple cfg-annotated items each get their own entry in the rust.cfg map.
    #[test]
    fn multiple_cfg_annotations() {
        let source = "#[cfg(test)]\nmod tests;\n#[cfg(feature = \"async\")]\nuse tokio::runtime;";
        let (parsed, _interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 2);

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(cfg.get("tests").map(String::as_str), Some("test"));
        assert_eq!(
            cfg.get("tokio::runtime").map(String::as_str),
            Some(r#"feature = "async""#)
        );
    }

    /// Items without a `#[cfg(...)]` attribute do NOT appear in rust.cfg.
    #[test]
    fn non_cfg_items_absent_from_rust_cfg() {
        let source = "use serde::Serialize;\nmod foo;";
        let (parsed, _, _) = parse_rust(source);

        // rust.cfg should be absent or empty — no cfg annotations on these items.
        let cfg: Option<HashMap<String, String>> = parsed.annotations.get(&RUST_CFG);
        assert!(
            cfg.is_none_or(|m| m.is_empty()),
            "items without #[cfg] must not appear in rust.cfg"
        );
    }

    // -----------------------------------------------------------------------
    // #[path = "..."] on mod items
    // -----------------------------------------------------------------------

    /// `#[path = "custom_path.rs"]` before `mod foo;` emits
    /// rust.path_override["foo"] = "custom_path.rs".
    #[test]
    fn path_override_on_mod_declaration() {
        let source = r#"#[path = "custom_path.rs"]
mod foo;"#;
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "foo");

        let overrides: HashMap<String, Vec<String>> = parsed
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .expect("rust.path_override annotation must be present");
        assert_eq!(
            overrides.get("foo").map(Vec::as_slice),
            Some(&["custom_path.rs".to_owned()][..]),
            "rust.path_override[\"foo\"] must equal [\"custom_path.rs\"]"
        );
    }

    /// Multiple `#[path = "..."]` on different mod items each get their own entry.
    #[test]
    fn multiple_path_overrides() {
        let source = r#"#[path = "a_impl.rs"]
mod a;
#[path = "b_impl.rs"]
mod b;"#;
        let (parsed, _interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 2);

        let overrides: HashMap<String, Vec<String>> = parsed
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .expect("rust.path_override annotation must be present");
        assert_eq!(overrides["a"], ["a_impl.rs"]);
        assert_eq!(overrides["b"], ["b_impl.rs"]);
    }

    /// `#[path = "..."]` does NOT appear on use declarations — only on mod items.
    #[test]
    fn path_override_absent_without_attribute() {
        let source = "mod plain;";
        let (parsed, _, _) = parse_rust(source);

        let overrides: Option<HashMap<String, Vec<String>>> =
            parsed.annotations.get(&RUST_PATH_OVERRIDE);
        assert!(
            overrides.is_none_or(|m| m.is_empty()),
            "mod items without #[path] must not appear in rust.path_override"
        );
    }

    // -----------------------------------------------------------------------
    // rust.visibility annotation
    // -----------------------------------------------------------------------

    /// `pub use foo::Bar;` emits rust.visibility["foo::Bar"] = "pub".
    #[test]
    fn pub_use_emits_visibility() {
        let source = "pub use foo::Bar;";
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "foo::Bar");

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(
            vis.get("foo::Bar").map(String::as_str),
            Some("pub"),
            "rust.visibility[\"foo::Bar\"] must equal \"pub\""
        );
    }

    /// `pub(crate) mod internal;` emits rust.visibility["internal"] = "pub(crate)".
    #[test]
    fn pub_crate_mod_emits_visibility() {
        let source = "pub(crate) mod internal;";
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "internal");

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(
            vis.get("internal").map(String::as_str),
            Some("pub(crate)"),
            "rust.visibility[\"internal\"] must equal \"pub(crate)\""
        );
    }

    /// `pub(super) use super::X;` emits rust.visibility["X"] = "pub(super)".
    /// Note: "super::" prefix is stripped from the specifier per existing convention.
    #[test]
    fn pub_super_use_emits_visibility() {
        let source = "pub(super) use super::X;";
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        // super:: is stripped from specifier
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "X");

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(
            vis.get("X").map(String::as_str),
            Some("pub(super)"),
            "rust.visibility[\"X\"] must equal \"pub(super)\""
        );
    }

    /// Private (no visibility modifier) items do NOT appear in rust.visibility.
    #[test]
    fn private_items_absent_from_visibility() {
        let source = "use foo::Bar;\nmod baz;";
        let (parsed, _, _) = parse_rust(source);

        let vis: Option<HashMap<String, String>> = parsed.annotations.get(&RUST_VISIBILITY);
        assert!(
            vis.is_none_or(|m| m.is_empty()),
            "private items must not appear in rust.visibility"
        );
    }

    /// `pub` plain `mod` (without pub use) emits rust.visibility for the mod name.
    #[test]
    fn pub_mod_emits_visibility() {
        let source = "pub mod utils;";
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "utils");

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(
            vis.get("utils").map(String::as_str),
            Some("pub"),
            "rust.visibility[\"utils\"] must equal \"pub\""
        );
    }

    /// pub use list emits visibility for every specifier in the list.
    #[test]
    fn pub_use_list_all_specifiers_get_visibility() {
        let source = "pub use foo::{Bar, Baz};";
        let (parsed, _interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 2);

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(vis.get("foo::Bar").map(String::as_str), Some("pub"));
        assert_eq!(vis.get("foo::Baz").map(String::as_str), Some("pub"));
    }

    // -----------------------------------------------------------------------
    // include!(...) macro invocations — ProvisionAvailable diagnostics
    // -----------------------------------------------------------------------

    /// `include!("generated.rs")` at the top level emits a ProvisionAvailable
    /// diagnostic whose message contains the path "generated.rs".
    #[test]
    fn include_macro_emits_diagnostic() {
        let source = r#"include!("generated.rs");"#;
        let (parsed, _, diagnostics) = parse_rust(source);

        // include! does not produce imports — it is handled via diagnostics.
        assert_eq!(
            parsed.imports.len(),
            0,
            "include! must not produce ImportRecords"
        );

        let diags = diagnostics.diagnostics();
        assert_eq!(diags.len(), 1, "expected one diagnostic for include!");
        assert_eq!(
            diags[0].code,
            ErrorCode::ProvisionAvailable,
            "include! diagnostic must use ErrorCode::ProvisionAvailable"
        );
        assert!(
            diags[0].message.contains("generated.rs"),
            "diagnostic message must include the path: got {:?}",
            diags[0].message
        );
    }

    /// Multiple `include!(...)` invocations each produce their own diagnostic.
    #[test]
    fn multiple_include_macros_emit_multiple_diagnostics() {
        let source = r#"include!("a.rs");
include!("b.rs");"#;
        let (_, _, diagnostics) = parse_rust(source);

        let diags = diagnostics.diagnostics();
        assert_eq!(
            diags.len(),
            2,
            "each include! invocation must produce a diagnostic"
        );
        assert!(diags
            .iter()
            .all(|d| d.code == ErrorCode::ProvisionAvailable));

        let messages: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("a.rs")));
        assert!(messages.iter().any(|m| m.contains("b.rs")));
    }

    /// A file without `include!` has no ProvisionAvailable diagnostics.
    #[test]
    fn no_include_macro_no_diagnostic() {
        let source = "use serde::Serialize;\nmod foo;";
        let (_, _, diagnostics) = parse_rust(source);

        let provision_diags: Vec<_> = diagnostics
            .diagnostics()
            .iter()
            .filter(|d| d.code == ErrorCode::ProvisionAvailable)
            .collect();
        assert!(
            provision_diags.is_empty(),
            "no include! means no ProvisionAvailable diagnostics"
        );
    }

    // -----------------------------------------------------------------------
    // Combined: cfg + visibility on the same item
    // -----------------------------------------------------------------------

    /// `#[cfg(test)]` before `pub mod tests;` emits both rust.cfg AND rust.visibility
    /// for "tests".
    #[test]
    fn cfg_and_visibility_combined() {
        let source = "#[cfg(test)]\npub mod tests;";
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "tests");

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(cfg.get("tests").map(String::as_str), Some("test"));

        let vis: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_VISIBILITY)
            .expect("rust.visibility annotation must be present");
        assert_eq!(vis.get("tests").map(String::as_str), Some("pub"));
    }

    /// `#[cfg(unix)]` and `#[path = "unix_impl.rs"]` both on the same mod item.
    #[test]
    fn cfg_and_path_override_combined() {
        let source = r#"#[cfg(unix)]
#[path = "unix_impl.rs"]
mod platform;"#;
        let (parsed, interner, _) = parse_rust(source);

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "platform");

        let cfg: HashMap<String, String> = parsed
            .annotations
            .get(&RUST_CFG)
            .expect("rust.cfg annotation must be present");
        assert_eq!(cfg.get("platform").map(String::as_str), Some("unix"));

        let overrides: HashMap<String, Vec<String>> = parsed
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .expect("rust.path_override annotation must be present");
        assert_eq!(overrides["platform"], ["unix_impl.rs"]);
    }

    /// Two `mod` declarations of one name get one entry each, in source order.
    #[test]
    fn path_override_has_one_entry_for_each_declaration_of_a_name() {
        let source = "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\n// Note.\nmod imp;\nmod other;";
        let (parsed, _, _) = parse_rust(source);

        let overrides: HashMap<String, Vec<String>> = parsed
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .expect("rust.path_override annotation must be present");
        assert_eq!(overrides["imp"], ["", "win.rs"]);
        assert!(!overrides.contains_key("other"));
    }

    /// Repeated `mod` declarations without any `#[path]` add no entry.
    #[test]
    fn path_override_absent_for_repeated_declarations_without_attribute() {
        let (parsed, _, _) = parse_rust("#[cfg(a)]\nmod imp;\n#[cfg(b)]\nmod imp;");

        let overrides: Option<HashMap<String, Vec<String>>> =
            parsed.annotations.get(&RUST_PATH_OVERRIDE);
        assert!(overrides.is_none());
    }
}
