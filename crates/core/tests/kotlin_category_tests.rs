//! Tests for Kotlin language classification.
//!
//! These tests define the correctness contract for Language::Kotlin
//! and FileCategory classification of .kt/.kts files.

use filescope_core::category::{FileCategory, Language};
use std::path::Path;

// --- Language::is_kotlin ---

mod kotlin_category {
    use super::*;

    #[test]
    fn kotlin_is_kotlin() {
        assert!(Language::Kotlin.is_kotlin());
    }

    #[test]
    fn typescript_is_not_kotlin() {
        assert!(!Language::TypeScript.is_kotlin());
    }

    #[test]
    fn rust_is_not_kotlin() {
        assert!(!Language::Rust.is_kotlin());
    }

    #[test]
    fn kotlin_is_not_typescript_family() {
        assert!(!Language::Kotlin.is_typescript_family());
    }

    // --- FileCategory::from_path for Kotlin ---

    #[test]
    fn from_path_kt() {
        assert_eq!(
            FileCategory::from_path(Path::new("src/main/kotlin/com/example/UserService.kt")),
            FileCategory::Source(Language::Kotlin)
        );
    }

    #[test]
    fn from_path_kts() {
        assert_eq!(
            FileCategory::from_path(Path::new("build.gradle.kts")),
            FileCategory::Source(Language::Kotlin)
        );
    }

    #[test]
    fn from_path_kt_in_test_dir() {
        assert_eq!(
            FileCategory::from_path(Path::new("src/test/kotlin/com/example/UserServiceTest.kt")),
            FileCategory::Source(Language::Kotlin)
        );
    }

    #[test]
    fn from_path_kt_simple_name() {
        assert_eq!(
            FileCategory::from_path(Path::new("Main.kt")),
            FileCategory::Source(Language::Kotlin)
        );
    }

    #[test]
    fn from_path_uppercase_kt_is_unknown() {
        // Extensions are case-sensitive
        assert_eq!(
            FileCategory::from_path(Path::new("src/Main.KT")),
            FileCategory::Unknown
        );
    }
}
