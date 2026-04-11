//! Tests for Rust language classification.
//!
//! These tests define the correctness contract for `Language::Rust`
//! and `FileCategory` classification of `.rs` files, including the
//! `is_rust()` predicate.

use filescope_core::category::{FileCategory, Language};
use std::path::Path;

// --- Language::is_rust ---

mod rust_category {
    use super::*;

    #[test]
    fn rust_is_rust() {
        assert!(Language::Rust.is_rust());
    }

    #[test]
    fn typescript_is_not_rust() {
        assert!(!Language::TypeScript.is_rust());
    }

    #[test]
    fn typescript_react_is_not_rust() {
        assert!(!Language::TypeScriptReact.is_rust());
    }

    #[test]
    fn javascript_is_not_rust() {
        assert!(!Language::JavaScript.is_rust());
    }

    #[test]
    fn javascript_react_is_not_rust() {
        assert!(!Language::JavaScriptReact.is_rust());
    }

    #[test]
    fn kotlin_is_not_rust() {
        assert!(!Language::Kotlin.is_rust());
    }

    #[test]
    fn php_is_not_rust() {
        assert!(!Language::Php.is_rust());
    }

    // --- Language::is_typescript_family for Rust ---

    #[test]
    fn rust_is_not_typescript_family() {
        // Rust uses its own grammar; it must not be dispatched to the TS parser.
        assert!(!Language::Rust.is_typescript_family());
    }

    // --- FileCategory::from_path for .rs ---

    #[test]
    fn from_path_rs_lib() {
        assert_eq!(
            FileCategory::from_path(Path::new("src/lib.rs")),
            FileCategory::Source(Language::Rust)
        );
    }

    #[test]
    fn from_path_rs_main() {
        assert_eq!(
            FileCategory::from_path(Path::new("src/main.rs")),
            FileCategory::Source(Language::Rust)
        );
    }

    #[test]
    fn from_path_rs_nested() {
        assert_eq!(
            FileCategory::from_path(Path::new("crates/core/src/category.rs")),
            FileCategory::Source(Language::Rust)
        );
    }

    #[test]
    fn from_path_uppercase_rs_is_unknown() {
        // Extensions are case-sensitive.
        assert_eq!(
            FileCategory::from_path(Path::new("src/Main.RS")),
            FileCategory::Unknown
        );
    }

    // --- Regression: existing extensions still classify correctly ---

    #[test]
    fn from_path_ts_regression() {
        assert_eq!(
            FileCategory::from_path(Path::new("src/main.ts")),
            FileCategory::Source(Language::TypeScript)
        );
    }

    #[test]
    fn from_path_unknown_regression() {
        assert_eq!(
            FileCategory::from_path(Path::new("binary.wasm")),
            FileCategory::Unknown
        );
    }
}
