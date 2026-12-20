//! Python file-type classification in the category module.

use soll_core::category::{FileCategory, Language};
use std::path::Path;

#[test]
fn python_is_python() {
    assert!(Language::Python.is_python());
}

#[test]
fn other_languages_are_not_python() {
    for language in [
        Language::TypeScript,
        Language::TypeScriptReact,
        Language::JavaScript,
        Language::JavaScriptReact,
        Language::Rust,
        Language::Kotlin,
        Language::Php,
        Language::GitHubActions,
    ] {
        assert!(!language.is_python(), "{language:?}");
    }
}

#[test]
fn python_is_not_in_the_typescript_family() {
    assert!(!Language::Python.is_typescript_family());
}

#[test]
fn python_is_not_another_language() {
    assert!(!Language::Python.is_rust());
    assert!(!Language::Python.is_kotlin());
    assert!(!Language::Python.is_php());
    assert!(!Language::Python.is_gha());
}

#[test]
fn py_file_is_python_source() {
    assert_eq!(
        FileCategory::from_path(Path::new("a/b.py")),
        FileCategory::Source(Language::Python)
    );
}

#[test]
fn py_file_in_the_root_is_python_source() {
    assert_eq!(
        FileCategory::from_path(Path::new("conftest.py")),
        FileCategory::Source(Language::Python)
    );
}

#[test]
fn pyi_stub_is_not_python_source() {
    assert_ne!(
        FileCategory::from_path(Path::new("a/b.pyi")),
        FileCategory::Source(Language::Python)
    );
    assert_eq!(
        FileCategory::from_path(Path::new("a/b.pyi")),
        FileCategory::Unknown
    );
}

#[test]
fn python_extension_match_is_case_sensitive() {
    assert_eq!(
        FileCategory::from_path(Path::new("a/B.PY")),
        FileCategory::Unknown
    );
}

#[test]
fn other_python_related_extensions_are_not_python_source() {
    for path in ["a/b.pyc", "a/b.pyw", "a/b.pyx", "a/b.ipynb", "a/b.python"] {
        assert_ne!(
            FileCategory::from_path(Path::new(path)),
            FileCategory::Source(Language::Python),
            "{path}"
        );
    }
}

#[test]
fn python_from_root_relative_classifies_py_files() {
    assert_eq!(
        FileCategory::from_root_relative("tests/test_a.py", Path::new("/repo/tests/test_a.py")),
        FileCategory::Source(Language::Python)
    );
}
