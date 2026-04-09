//! Tests for convention-based KotlinResolver.
//!
//! Verifies that KotlinResolver correctly:
//! 1. Resolves fully-qualified imports to files via package→directory + name→filename convention
//! 2. Returns External for non-workspace packages
//! 3. Returns Unresolved diagnostic when convention doesn't hold
//! 4. Handles multiple source roots

use filescope_core::{Interner, MemoryFs};
use filescope_resolver::kotlin::KotlinResolver;
use filescope_resolver::Resolve;
use std::path::{Path, PathBuf};

mod kotlin_resolver {
    use super::*;

    fn setup_vfs() -> MemoryFs {
        let mut vfs = MemoryFs::new();
        // Standard Kotlin project structure
        vfs.add_file(
            "src/main/kotlin/com/example/service/UserService.kt",
            "package com.example.service\nclass UserService",
        );
        vfs.add_file(
            "src/main/kotlin/com/example/repository/UserRepository.kt",
            "package com.example.repository\nclass UserRepository",
        );
        vfs.add_file(
            "src/main/kotlin/com/example/model/User.kt",
            "package com.example.model\ndata class User(val id: Long)",
        );
        vfs.add_file(
            "src/test/kotlin/com/example/service/UserServiceTest.kt",
            "package com.example.service\nclass UserServiceTest",
        );
        vfs
    }

    fn make_resolver() -> KotlinResolver {
        KotlinResolver::new(
            vec![
                PathBuf::from("src/main/kotlin"),
                PathBuf::from("src/test/kotlin"),
            ],
            vec!["com.example".to_string()],
        )
    }

    // --- Basic resolution ---

    #[test]
    fn resolves_simple_import() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        let result = resolver.resolve(
            "com.example.service.UserService",
            Path::new("src/main/kotlin/com/example/controller/UserController.kt"),
            &mut interner,
            &vfs,
        );

        assert!(result.is_ok());
        match result.unwrap() {
            filescope_resolver::ResolvedModule::Source { path, .. } => {
                assert_eq!(
                    path,
                    PathBuf::from("src/main/kotlin/com/example/service/UserService.kt")
                );
            }
            other => panic!("Expected Source, got {:?}", other),
        }
    }

    #[test]
    fn resolves_from_test_source_root() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        let result = resolver.resolve(
            "com.example.service.UserServiceTest",
            Path::new("src/test/kotlin/com/example/integration/IntegrationTest.kt"),
            &mut interner,
            &vfs,
        );

        assert!(result.is_ok());
        match result.unwrap() {
            filescope_resolver::ResolvedModule::Source { path, .. } => {
                assert_eq!(
                    path,
                    PathBuf::from("src/test/kotlin/com/example/service/UserServiceTest.kt")
                );
            }
            other => panic!("Expected Source, got {:?}", other),
        }
    }

    // --- External packages ---

    #[test]
    fn returns_external_for_non_workspace_package() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        let result = resolver.resolve(
            "org.springframework.web.bind.annotation.RestController",
            Path::new("src/main/kotlin/com/example/controller/UserController.kt"),
            &mut interner,
            &vfs,
        );

        assert!(result.is_ok());
        match result.unwrap() {
            filescope_resolver::ResolvedModule::External { package_name } => {
                assert_eq!(package_name, "org.springframework.web.bind.annotation");
            }
            other => panic!("Expected External, got {:?}", other),
        }
    }

    #[test]
    fn returns_external_for_kotlin_stdlib() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        let result = resolver.resolve(
            "kotlin.collections.List",
            Path::new("src/main/kotlin/com/example/service/UserService.kt"),
            &mut interner,
            &vfs,
        );

        assert!(result.is_ok());
        match result.unwrap() {
            filescope_resolver::ResolvedModule::External { .. } => {}
            other => panic!("Expected External, got {:?}", other),
        }
    }

    // --- Unresolved ---

    #[test]
    fn returns_error_for_unresolved_workspace_import() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        // Import from workspace package but file doesn't exist
        let result = resolver.resolve(
            "com.example.service.NonExistent",
            Path::new("src/main/kotlin/com/example/controller/UserController.kt"),
            &mut interner,
            &vfs,
        );

        assert!(
            result.is_err(),
            "Should fail for non-existent workspace file"
        );
    }

    // --- Wildcard imports ---

    #[test]
    fn returns_error_for_wildcard_import() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        // Wildcard imports can't be resolved to a single file
        let result = resolver.resolve(
            "com.example.model.*",
            Path::new("src/main/kotlin/com/example/service/UserService.kt"),
            &mut interner,
            &vfs,
        );

        // Wildcard should be unresolved (can't map to a single file)
        assert!(result.is_err());
    }

    // --- Edge cases ---

    #[test]
    fn handles_single_segment_import() {
        let vfs = setup_vfs();
        let mut interner = Interner::new();
        let resolver = make_resolver();

        // Single segment (no dots) — likely external
        let result = resolver.resolve(
            "SomeClass",
            Path::new("src/main/kotlin/com/example/Main.kt"),
            &mut interner,
            &vfs,
        );

        // Should resolve as external (no package prefix matches)
        assert!(result.is_ok());
        match result.unwrap() {
            filescope_resolver::ResolvedModule::External { .. } => {}
            other => panic!("Expected External, got {:?}", other),
        }
    }
}
