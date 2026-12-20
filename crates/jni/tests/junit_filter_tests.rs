//! Tests for the JNI contract that the JUnit PostDiscoveryFilter depends on.
//!
//! Verifies that `get_affected_tests` correctly intersects the affected set
//! with a test file list, which is the core operation that
//! `SollTestFilter` relies on via JNI.

use soll_core::vfs::MemoryFs;
use soll_jni::SollJni;

mod junit_filter {
    use super::*;

    fn build_project_with_tests() -> (MemoryFs, Vec<String>) {
        let mut fs = MemoryFs::new();

        // Production code
        fs.add_file(
            "project/src/main/kotlin/com/example/UserService.kt",
            "package com.example\n\nclass UserService {}",
        );
        fs.add_file(
            "project/src/main/kotlin/com/example/OrderService.kt",
            "package com.example\nimport com.example.UserService\n\nclass OrderService {}",
        );
        fs.add_file(
            "project/src/main/kotlin/com/example/PaymentService.kt",
            "package com.example\n\nclass PaymentService {}",
        );

        // Test files
        fs.add_file(
            "project/src/test/kotlin/com/example/UserServiceTest.kt",
            "package com.example\nimport com.example.UserService\n\nclass UserServiceTest {}",
        );
        fs.add_file(
            "project/src/test/kotlin/com/example/OrderServiceTest.kt",
            "package com.example\nimport com.example.OrderService\n\nclass OrderServiceTest {}",
        );
        fs.add_file(
            "project/src/test/kotlin/com/example/PaymentServiceTest.kt",
            "package com.example\nimport com.example.PaymentService\n\nclass PaymentServiceTest {}",
        );

        let files = vec![
            "project/src/main/kotlin/com/example/UserService.kt".to_string(),
            "project/src/main/kotlin/com/example/OrderService.kt".to_string(),
            "project/src/main/kotlin/com/example/PaymentService.kt".to_string(),
            "project/src/test/kotlin/com/example/UserServiceTest.kt".to_string(),
            "project/src/test/kotlin/com/example/OrderServiceTest.kt".to_string(),
            "project/src/test/kotlin/com/example/PaymentServiceTest.kt".to_string(),
        ];
        (fs, files)
    }

    // --- Affected tests match expected filter behavior ---

    #[test]
    fn change_to_leaf_service_affects_direct_test() {
        let (fs, files) = build_project_with_tests();
        let (inner, _) = SollJni::build("project", &files, &fs);

        let test_files = vec![
            "src/test/kotlin/com/example/UserServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/OrderServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/PaymentServiceTest.kt".to_string(),
        ];

        let result = inner.get_affected_tests(
            &["src/main/kotlin/com/example/UserService.kt".to_string()],
            &test_files,
            soll_graph::SelectionTask::default(),
        );

        assert!(
            result
                .affected_tests
                .contains(&"src/test/kotlin/com/example/UserServiceTest.kt".to_string()),
            "UserServiceTest directly imports UserService"
        );
    }

    #[test]
    fn change_to_leaf_service_affects_transitive_test() {
        let (fs, files) = build_project_with_tests();
        let (inner, _) = SollJni::build("project", &files, &fs);

        let test_files = vec![
            "src/test/kotlin/com/example/UserServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/OrderServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/PaymentServiceTest.kt".to_string(),
        ];

        let result = inner.get_affected_tests(
            &["src/main/kotlin/com/example/UserService.kt".to_string()],
            &test_files,
            soll_graph::SelectionTask::default(),
        );

        assert!(
            result
                .affected_tests
                .contains(&"src/test/kotlin/com/example/OrderServiceTest.kt".to_string()),
            "OrderService imports UserService, so OrderServiceTest is transitively affected"
        );
    }

    #[test]
    fn change_to_leaf_service_does_not_affect_unrelated_test() {
        let (fs, files) = build_project_with_tests();
        let (inner, _) = SollJni::build("project", &files, &fs);

        let test_files = vec![
            "src/test/kotlin/com/example/UserServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/OrderServiceTest.kt".to_string(),
            "src/test/kotlin/com/example/PaymentServiceTest.kt".to_string(),
        ];

        let result = inner.get_affected_tests(
            &["src/main/kotlin/com/example/UserService.kt".to_string()],
            &test_files,
            soll_graph::SelectionTask::default(),
        );

        assert!(
            !result
                .affected_tests
                .contains(&"src/test/kotlin/com/example/PaymentServiceTest.kt".to_string()),
            "PaymentService does not depend on UserService"
        );
    }

    // --- Empty scenarios ---

    #[test]
    fn no_changed_files_returns_empty_affected_tests() {
        let (fs, files) = build_project_with_tests();
        let (inner, _) = SollJni::build("project", &files, &fs);

        let test_files = vec!["src/test/kotlin/com/example/UserServiceTest.kt".to_string()];

        let result =
            inner.get_affected_tests(&[], &test_files, soll_graph::SelectionTask::default());
        assert!(
            result.affected_tests.is_empty(),
            "no changes means no affected tests"
        );
    }

    #[test]
    fn no_test_files_returns_empty_affected_tests() {
        let (fs, files) = build_project_with_tests();
        let (inner, _) = SollJni::build("project", &files, &fs);

        let result = inner.get_affected_tests(
            &["src/main/kotlin/com/example/UserService.kt".to_string()],
            &[],
            soll_graph::SelectionTask::default(),
        );
        assert!(
            result.affected_tests.is_empty(),
            "no test files to intersect with"
        );
    }

    // --- JSON output format (matches what JUnit filter parses) ---

    #[test]
    fn affected_tests_json_has_expected_structure() {
        let (fs, files) = build_project_with_tests();
        let json = soll_jni::get_affected_tests_inner(
            "project",
            &files,
            &["src/main/kotlin/com/example/PaymentService.kt".to_string()],
            &["src/test/kotlin/com/example/PaymentServiceTest.kt".to_string()],
            &fs,
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let tests = parsed["affectedTests"].as_array().unwrap();
        assert_eq!(tests.len(), 1);
        assert_eq!(
            tests[0].as_str().unwrap(),
            "src/test/kotlin/com/example/PaymentServiceTest.kt"
        );
    }
}
