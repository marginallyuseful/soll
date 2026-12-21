//! Tests for the JNI binding surface's inner Rust logic.
//!
//! Tests the pure-Rust API (`SollJni`) that underlies the JNI exports,
//! without requiring a JVM. This mirrors the pattern in `crates/napi/` where
//! `SollInner` is tested independently of the napi runtime.

use soll_core::vfs::MemoryFs;
use soll_graph::SelectionTask;
use soll_jni::SollJni;

mod jni_api {
    use super::*;

    fn build_ts_project() -> (MemoryFs, Vec<String>) {
        let mut fs = MemoryFs::new();
        fs.add_file("project/src/utils.ts", "export const x = 1;");
        fs.add_file(
            "project/src/app.ts",
            "import { x } from './utils';\nexport const y = x;",
        );
        fs.add_file("project/src/standalone.ts", "export const z = 42;");

        let files = vec![
            "project/src/utils.ts".to_string(),
            "project/src/app.ts".to_string(),
            "project/src/standalone.ts".to_string(),
        ];
        (fs, files)
    }

    fn build_kt_project() -> (MemoryFs, Vec<String>) {
        let mut fs = MemoryFs::new();
        fs.add_file(
            "project/src/main/kotlin/com/example/StringHelper.kt",
            "package com.example\n\nclass StringHelper {\n    fun format(s: String): String = s\n}",
        );
        fs.add_file(
            "project/src/main/kotlin/com/example/App.kt",
            "package com.example\nimport com.example.StringHelper\n\nfun main() {}",
        );

        let files = vec![
            "project/src/main/kotlin/com/example/StringHelper.kt".to_string(),
            "project/src/main/kotlin/com/example/App.kt".to_string(),
        ];
        (fs, files)
    }

    // --- build ---

    #[test]
    fn build_returns_file_count() {
        let (fs, files) = build_ts_project();
        let (_inner, result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        assert_eq!(result.file_count, 3);
    }

    #[test]
    fn build_returns_edge_count() {
        let (fs, files) = build_ts_project();
        let (_inner, result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        assert!(result.edge_count >= 1, "app.ts imports utils.ts");
    }

    #[test]
    fn build_graph_inner_returns_valid_json() {
        let (fs, files) = build_ts_project();
        let json = soll_jni::build_graph_inner("project", &files, &fs);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.get("fileCount").is_some());
        assert!(parsed.get("edgeCount").is_some());
    }

    // --- get_affected_files ---

    #[test]
    fn affected_files_includes_dependents() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected =
            inner.get_affected_files(&["src/utils.ts".to_string()], SelectionTask::default());
        let paths: Vec<&str> = affected
            .affected_files
            .iter()
            .map(|f| f.path.as_str())
            .collect();
        assert!(paths.contains(&"src/utils.ts"), "changed file itself");
        assert!(paths.contains(&"src/app.ts"), "app.ts depends on utils.ts");
    }

    #[test]
    fn affected_files_excludes_unrelated() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected =
            inner.get_affected_files(&["src/utils.ts".to_string()], SelectionTask::default());
        let paths: Vec<&str> = affected
            .affected_files
            .iter()
            .map(|f| f.path.as_str())
            .collect();
        assert!(
            !paths.contains(&"src/standalone.ts"),
            "standalone.ts does not depend on utils.ts"
        );
    }

    #[test]
    fn affected_files_json_wrapper() {
        let (fs, files) = build_ts_project();
        let json = soll_jni::get_affected_files_inner(
            "project",
            &files,
            &["src/utils.ts".to_string()],
            &fs,
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.get("affectedFiles").is_some());
    }

    // --- get_affected_tests ---

    #[test]
    fn affected_tests_for_task_selects_with_the_test_task() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let changed = vec!["src/utils.ts".to_string()];
        let test_files = vec!["src/app.ts".to_string(), "src/standalone.ts".to_string()];

        let result = inner
            .get_affected_tests_for_task(&changed, &test_files, "test")
            .expect("the test task is accepted");

        assert_eq!(
            result.affected_tests,
            inner
                .get_affected_tests(&changed, &test_files)
                .affected_tests
        );
    }

    #[test]
    fn affected_tests_for_task_rejects_the_typecheck_task() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");

        let result = inner.get_affected_tests_for_task(
            &["src/utils.ts".to_string()],
            &["src/app.ts".to_string()],
            "typecheck",
        );

        assert!(result.is_err());
    }

    #[test]
    fn affected_tests_for_task_rejects_an_unknown_task() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");

        let result = inner.get_affected_tests_for_task(
            &["src/utils.ts".to_string()],
            &["src/app.ts".to_string()],
            "lint",
        );

        assert!(result.is_err());
    }

    #[test]
    fn affected_tests_filters_test_files() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let test_files = vec!["src/app.ts".to_string()];
        let result = inner.get_affected_tests(&["src/utils.ts".to_string()], &test_files);
        assert!(
            result.affected_tests.contains(&"src/app.ts".to_string()),
            "app.ts depends on utils.ts and is a test file"
        );
    }

    #[test]
    fn affected_tests_excludes_non_test_affected_files() {
        let (fs, files) = build_ts_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let test_files = vec!["src/standalone.ts".to_string()];
        let result = inner.get_affected_tests(&["src/utils.ts".to_string()], &test_files);
        assert!(
            result.affected_tests.is_empty(),
            "standalone.ts is not affected by utils.ts change"
        );
    }

    // --- Kotlin support ---

    #[test]
    fn build_supports_kotlin() {
        let (fs, files) = build_kt_project();
        let (_inner, result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        assert_eq!(result.file_count, 2);
    }

    fn build_type_only_project() -> (MemoryFs, Vec<String>) {
        let mut fs = MemoryFs::new();
        fs.add_file("project/src/b.ts", "export type T = number;");
        fs.add_file(
            "project/src/a.ts",
            "import type { T } from './b'; export const a: T = 1;",
        );
        fs.add_file("project/src/a.test.ts", "import { a } from './a'; a;");
        let files = vec![
            "project/src/b.ts".to_string(),
            "project/src/a.ts".to_string(),
            "project/src/a.test.ts".to_string(),
        ];
        (fs, files)
    }

    #[test]
    fn affected_files_default_keeps_a_type_only_edge() {
        let (fs, files) = build_type_only_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected =
            inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::default());
        assert!(affected
            .affected_files
            .iter()
            .any(|f| f.path == "src/a.test.ts"));
    }

    #[test]
    fn affected_files_for_the_typecheck_task_keep_a_type_only_edge() {
        let (fs, files) = build_type_only_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected =
            inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::Typecheck);
        assert!(affected
            .affected_files
            .iter()
            .any(|f| f.path == "src/a.test.ts"));
    }

    #[test]
    fn affected_files_for_the_test_task_drop_a_type_only_edge() {
        let (fs, files) = build_type_only_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected = inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::Test);
        assert!(!affected
            .affected_files
            .iter()
            .any(|f| f.path == "src/a.test.ts"));
    }

    #[test]
    fn affected_tests_drop_a_type_only_edge() {
        let (fs, files) = build_type_only_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let test_files = vec!["src/a.test.ts".to_string()];
        let result = inner.get_affected_tests(&["src/b.ts".to_string()], &test_files);
        assert!(result.affected_tests.is_empty());
    }

    fn build_barrel_project() -> (MemoryFs, Vec<String>) {
        let mut fs = MemoryFs::new();
        fs.add_file("project/src/a.ts", "export const a = 1;");
        fs.add_file("project/src/b.ts", "export const b = 2;");
        fs.add_file(
            "project/src/index.ts",
            "export { a } from './a';\nexport { b } from './b';",
        );
        fs.add_file("project/src/a.test.ts", "import { a } from './index';\na;");
        let files = vec![
            "project/src/a.ts".to_string(),
            "project/src/b.ts".to_string(),
            "project/src/index.ts".to_string(),
            "project/src/a.test.ts".to_string(),
        ];
        (fs, files)
    }

    #[test]
    fn affected_tests_wrapper_selects_a_test_through_a_barrel_for_an_unread_export() {
        let (fs, files) = build_barrel_project();
        let json = soll_jni::get_affected_tests_inner(
            "project",
            &files,
            &["src/b.ts".to_string()],
            &["src/a.test.ts".to_string()],
            &fs,
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed["affectedTests"],
            serde_json::json!(["src/a.test.ts"])
        );
    }

    #[test]
    fn affected_files_for_the_typecheck_task_prune_an_unread_barrel_export() {
        let (fs, files) = build_barrel_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let affected =
            inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::Typecheck);
        assert!(!affected
            .affected_files
            .iter()
            .any(|f| f.path == "src/a.test.ts"));
    }

    #[test]
    fn affected_tests_select_through_a_barrel() {
        let (fs, files) = build_barrel_project();
        let (inner, _result) = SollJni::build("project", &files, &fs).expect("the graph builds");
        let result =
            inner.get_affected_tests(&["src/b.ts".to_string()], &["src/a.test.ts".to_string()]);
        assert_eq!(result.affected_tests, ["src/a.test.ts"]);
    }
}
