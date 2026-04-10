//! Tests for PHP file-type classification.
//!
//! These tests define the correctness contract for `.php` extension handling
//! in the `category` module. They cover the `Language::Php` variant,
//! the `is_php()` predicate, and `FileCategory::from_path` mapping.

use filescope_core::category::{FileCategory, Language};
use std::path::Path;

// --- Language::is_php ---

#[test]
fn php_is_php() {
    assert!(Language::Php.is_php());
}

#[test]
fn typescript_is_not_php() {
    assert!(!Language::TypeScript.is_php());
}

#[test]
fn typescript_react_is_not_php() {
    assert!(!Language::TypeScriptReact.is_php());
}

#[test]
fn javascript_is_not_php() {
    assert!(!Language::JavaScript.is_php());
}

#[test]
fn javascript_react_is_not_php() {
    assert!(!Language::JavaScriptReact.is_php());
}

#[test]
fn rust_is_not_php() {
    assert!(!Language::Rust.is_php());
}

// --- Language::is_typescript_family for Php ---

#[test]
fn php_is_not_typescript_family() {
    // PHP uses its own grammar; it must not be dispatched to the TS parser.
    assert!(!Language::Php.is_typescript_family());
}

// --- FileCategory::from_path for .php ---

#[test]
fn from_path_php_simple() {
    assert_eq!(
        FileCategory::from_path(Path::new("index.php")),
        FileCategory::Source(Language::Php)
    );
}

#[test]
fn from_path_php_nested_model() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/Models/User.php")),
        FileCategory::Source(Language::Php)
    );
}

#[test]
fn from_path_php_controller() {
    assert_eq!(
        FileCategory::from_path(Path::new("app/Http/Controllers/FooController.php")),
        FileCategory::Source(Language::Php)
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
fn from_path_rs_regression() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/lib.rs")),
        FileCategory::Source(Language::Rust)
    );
}

#[test]
fn from_path_unknown_regression() {
    assert_eq!(
        FileCategory::from_path(Path::new("binary.wasm")),
        FileCategory::Unknown
    );
}
