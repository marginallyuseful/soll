//! Tests for FileCategory, Language, and DataLanguage classification.
//!
//! These tests define the correctness contract for file-type classification
//! based on path extensions. They serve as the specification for the
//! `category` module implementation.

use soll_core::category::{DataLanguage, FileCategory, Language};
use std::path::Path;

// --- Language::is_typescript_family ---

#[test]
fn typescript_is_typescript_family() {
    assert!(Language::TypeScript.is_typescript_family());
}

#[test]
fn typescript_react_is_typescript_family() {
    assert!(Language::TypeScriptReact.is_typescript_family());
}

#[test]
fn javascript_is_typescript_family() {
    // JS uses the same tree-sitter grammar family as TS, so this must return true.
    assert!(Language::JavaScript.is_typescript_family());
}

#[test]
fn javascript_react_is_typescript_family() {
    assert!(Language::JavaScriptReact.is_typescript_family());
}

#[test]
fn rust_is_not_typescript_family() {
    assert!(!Language::Rust.is_typescript_family());
}

// --- FileCategory::from_path ---

#[test]
fn from_path_ts() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/main.ts")),
        FileCategory::Source(Language::TypeScript)
    );
}

#[test]
fn from_path_tsx() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/App.tsx")),
        FileCategory::Source(Language::TypeScriptReact)
    );
}

#[test]
fn from_path_js() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/index.js")),
        FileCategory::Source(Language::JavaScript)
    );
}

#[test]
fn from_path_jsx() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/App.jsx")),
        FileCategory::Source(Language::JavaScriptReact)
    );
}

#[test]
fn from_path_rs() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/lib.rs")),
        FileCategory::Source(Language::Rust)
    );
}

#[test]
fn from_path_json() {
    assert_eq!(
        FileCategory::from_path(Path::new("package.json")),
        FileCategory::Data(DataLanguage::Json)
    );
}

#[test]
fn from_path_yaml() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/ci.yaml")),
        FileCategory::Data(DataLanguage::Yaml)
    );
}

#[test]
fn from_path_yml() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/ci.yml")),
        FileCategory::Data(DataLanguage::Yaml)
    );
}

#[test]
fn from_path_toml() {
    assert_eq!(
        FileCategory::from_path(Path::new("Cargo.toml")),
        FileCategory::Data(DataLanguage::Toml)
    );
}

#[test]
fn from_path_css() {
    assert_eq!(
        FileCategory::from_path(Path::new("styles/main.css")),
        FileCategory::Config
    );
}

#[test]
fn from_path_html() {
    assert_eq!(
        FileCategory::from_path(Path::new("public/index.html")),
        FileCategory::Config
    );
}

#[test]
fn from_path_md() {
    assert_eq!(
        FileCategory::from_path(Path::new("README.md")),
        FileCategory::Config
    );
}

#[test]
fn from_path_unknown_extension() {
    assert_eq!(
        FileCategory::from_path(Path::new("binary.wasm")),
        FileCategory::Unknown
    );
}

#[test]
fn from_path_no_extension() {
    assert_eq!(
        FileCategory::from_path(Path::new("Makefile")),
        FileCategory::Unknown
    );
}

#[test]
fn from_path_uppercase_extension_is_unknown() {
    // Extensions are case-sensitive; .TS is not the same as .ts.
    // This ensures we do not silently mis-classify files on case-insensitive OSes.
    assert_eq!(
        FileCategory::from_path(Path::new("src/Main.TS")),
        FileCategory::Unknown
    );
}

#[test]
fn from_path_module_extensions_are_parsed_like_js_and_ts() {
    for (path, language) in [
        ("src/tool.mjs", Language::JavaScript),
        ("src/tool.cjs", Language::JavaScript),
        ("src/tool.mts", Language::TypeScript),
        ("src/tool.cts", Language::TypeScript),
        ("src/tool.d.mts", Language::TypeScript),
        ("src/tool.d.cts", Language::TypeScript),
    ] {
        assert_eq!(
            FileCategory::from_path(Path::new(path)),
            FileCategory::Source(language),
            "{path}"
        );
    }
}
