//! Integration tests for `parse_json` — the JSON jest.config.json extractor.

use soll_jest_config::{parse_json, ConfigOption, JestConfig, SkipReason};

// ── helpers ──────────────────────────────────────────────────────────────────

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).expect("test fixture must be valid JSON")
}

// ── empty / minimal config ────────────────────────────────────────────────────

#[test]
fn parse_json_empty_object_returns_defaults() {
    let cfg = parse_json(&json("{}"));
    // testMatch defaults must be applied when absent
    assert_eq!(
        cfg.test_match,
        vec![
            "**/__tests__/**/*.[jt]s?(x)".to_string(),
            "**/?(*.)+(spec|test).[jt]s?(x)".to_string(),
        ]
    );
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.test_path_ignore_patterns.is_empty());
    assert!(cfg.skipped.is_empty());
}

// ── preset ────────────────────────────────────────────────────────────────────

#[test]
fn parse_json_extracts_preset() {
    let cfg = parse_json(&json(r#"{ "preset": "ts-jest" }"#));
    assert_eq!(cfg.file_refs.len(), 1);
    let r = &cfg.file_refs[0];
    assert_eq!(r.option, ConfigOption::Preset);
    assert_eq!(r.specifier, "ts-jest");
}

// ── globalSetup / globalTeardown ─────────────────────────────────────────────

#[test]
fn parse_json_extracts_global_setup() {
    let cfg = parse_json(&json(r#"{ "globalSetup": "./setup.js" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::GlobalSetup)
        .unwrap();
    assert_eq!(r.specifier, "./setup.js");
}

#[test]
fn parse_json_extracts_global_teardown() {
    let cfg = parse_json(&json(r#"{ "globalTeardown": "./teardown.js" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::GlobalTeardown)
        .unwrap();
    assert_eq!(r.specifier, "./teardown.js");
}

// ── testEnvironment ───────────────────────────────────────────────────────────

#[test]
fn parse_json_maps_node_shorthand() {
    let cfg = parse_json(&json(r#"{ "testEnvironment": "node" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::TestEnvironment)
        .unwrap();
    assert_eq!(r.specifier, "jest-environment-node");
}

#[test]
fn parse_json_maps_jsdom_shorthand() {
    let cfg = parse_json(&json(r#"{ "testEnvironment": "jsdom" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::TestEnvironment)
        .unwrap();
    assert_eq!(r.specifier, "jest-environment-jsdom");
}

#[test]
fn parse_json_preserves_custom_test_environment() {
    let cfg = parse_json(&json(
        r#"{ "testEnvironment": "@jest/environment-custom" }"#,
    ));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::TestEnvironment)
        .unwrap();
    assert_eq!(r.specifier, "@jest/environment-custom");
}

// ── resolver / testRunner / runner ───────────────────────────────────────────

#[test]
fn parse_json_extracts_resolver() {
    let cfg = parse_json(&json(r#"{ "resolver": "jest-pnp-resolver" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::Resolver)
        .unwrap();
    assert_eq!(r.specifier, "jest-pnp-resolver");
}

#[test]
fn parse_json_extracts_test_runner() {
    let cfg = parse_json(&json(r#"{ "testRunner": "jasmine2" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::TestRunner)
        .unwrap();
    assert_eq!(r.specifier, "jasmine2");
}

#[test]
fn parse_json_extracts_runner() {
    let cfg = parse_json(&json(r#"{ "runner": "jest-runner-eslint" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::Runner)
        .unwrap();
    assert_eq!(r.specifier, "jest-runner-eslint");
}

// ── setupFiles / setupFilesAfterFramework ─────────────────────────────────────

#[test]
fn parse_json_extracts_setup_files_array() {
    let cfg = parse_json(&json(
        r#"{ "setupFiles": ["./setup-a.js", "./setup-b.js"] }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::SetupFiles)
        .collect();
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "./setup-a.js");
    assert_eq!(refs[1].specifier, "./setup-b.js");
}

#[test]
fn parse_json_extracts_setup_files_after_framework() {
    let cfg = parse_json(&json(
        r#"{ "setupFilesAfterFramework": ["@testing-library/jest-dom"] }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::SetupFilesAfterFramework)
        .collect();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@testing-library/jest-dom");
}

// ── snapshotResolver ──────────────────────────────────────────────────────────

#[test]
fn parse_json_extracts_snapshot_resolver() {
    let cfg = parse_json(&json(
        r#"{ "snapshotResolver": "./custom-snapshot-resolver.js" }"#,
    ));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::SnapshotResolver)
        .unwrap();
    assert_eq!(r.specifier, "./custom-snapshot-resolver.js");
}

// ── snapshotSerializers ───────────────────────────────────────────────────────

#[test]
fn parse_json_extracts_snapshot_serializers() {
    let cfg = parse_json(&json(
        r#"{ "snapshotSerializers": ["enzyme-to-json/serializer"] }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::SnapshotSerializers)
        .collect();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "enzyme-to-json/serializer");
}

// ── dependencyExtractor / testResultsProcessor / prettierPath ────────────────

#[test]
fn parse_json_extracts_dependency_extractor() {
    let cfg = parse_json(&json(
        r#"{ "dependencyExtractor": "./custom-dep-extractor.js" }"#,
    ));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::DependencyExtractor)
        .unwrap();
    assert_eq!(r.specifier, "./custom-dep-extractor.js");
}

#[test]
fn parse_json_extracts_test_results_processor() {
    let cfg = parse_json(&json(r#"{ "testResultsProcessor": "jest-junit" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::TestResultsProcessor)
        .unwrap();
    assert_eq!(r.specifier, "jest-junit");
}

#[test]
fn parse_json_extracts_prettier_path() {
    let cfg = parse_json(&json(r#"{ "prettierPath": "prettier" }"#));
    let r = cfg
        .file_refs
        .iter()
        .find(|r| r.option == ConfigOption::PrettierPath)
        .unwrap();
    assert_eq!(r.specifier, "prettier");
}

// ── transform ─────────────────────────────────────────────────────────────────

#[test]
fn parse_json_extracts_transform_string_values() {
    let cfg = parse_json(&json(
        r#"{
        "transform": {
            "^.+\\.tsx?$": "ts-jest"
        }
    }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::Transform)
        .collect();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn parse_json_extracts_transform_tuple_values() {
    let cfg = parse_json(&json(
        r#"{
        "transform": {
            "^.+\\.tsx?$": ["@swc/jest", { "jsc": {} }]
        }
    }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::Transform)
        .collect();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@swc/jest");
}

#[test]
fn parse_json_extracts_transform_multiple_entries() {
    let cfg = parse_json(&json(
        r#"{
        "transform": {
            "^.+\\.tsx?$": "ts-jest",
            "^.+\\.svg$": "jest-svg-transformer"
        }
    }"#,
    ));
    let refs: Vec<_> = cfg
        .file_refs
        .iter()
        .filter(|r| r.option == ConfigOption::Transform)
        .collect();
    assert_eq!(refs.len(), 2);
    let specifiers: Vec<&str> = refs.iter().map(|r| r.specifier.as_str()).collect();
    assert!(specifiers.contains(&"ts-jest"));
    assert!(specifiers.contains(&"jest-svg-transformer"));
}

// ── testMatch / testPathIgnorePatterns ────────────────────────────────────────

#[test]
fn parse_json_extracts_test_match() {
    let cfg = parse_json(&json(r#"{ "testMatch": ["**/*.test.ts"] }"#));
    assert_eq!(cfg.test_match, vec!["**/*.test.ts".to_string()]);
}

#[test]
fn parse_json_extracts_test_path_ignore_patterns() {
    let cfg = parse_json(&json(
        r#"{ "testPathIgnorePatterns": ["/node_modules/", "/dist/"] }"#,
    ));
    assert_eq!(
        cfg.test_path_ignore_patterns,
        vec!["/node_modules/".to_string(), "/dist/".to_string()]
    );
}

// ── unknown keys are silently ignored ────────────────────────────────────────

#[test]
fn parse_json_ignores_unknown_keys() {
    let cfg = parse_json(&json(r#"{ "verbose": true, "bail": 1 }"#));
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.skipped.is_empty());
}

// ── comprehensive config ──────────────────────────────────────────────────────

#[test]
fn parse_json_full_config() {
    let cfg = parse_json(&json(
        r#"{
        "preset": "ts-jest",
        "testEnvironment": "node",
        "setupFiles": ["./setup.js"],
        "setupFilesAfterFramework": ["@testing-library/jest-dom"],
        "testMatch": ["**/*.spec.ts"],
        "testPathIgnorePatterns": ["/node_modules/"],
        "transform": {
            "^.+\\.ts$": ["ts-jest", {}]
        },
        "resolver": "jest-pnp-resolver"
    }"#,
    ));

    // preset
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Preset && r.specifier == "ts-jest"));
    // testEnvironment mapped
    assert!(cfg.file_refs.iter().any(
        |r| r.option == ConfigOption::TestEnvironment && r.specifier == "jest-environment-node"
    ));
    // setupFiles
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SetupFiles && r.specifier == "./setup.js"));
    // setupFilesAfterFramework
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SetupFilesAfterFramework
            && r.specifier == "@testing-library/jest-dom"));
    // transform
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Transform && r.specifier == "ts-jest"));
    // resolver
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Resolver && r.specifier == "jest-pnp-resolver"));
    // testMatch
    assert_eq!(cfg.test_match, vec!["**/*.spec.ts".to_string()]);
    // testPathIgnorePatterns
    assert_eq!(
        cfg.test_path_ignore_patterns,
        vec!["/node_modules/".to_string()]
    );
}

// ── type derivations ──────────────────────────────────────────────────────────

#[test]
fn jest_config_is_clone_and_debug() {
    let cfg = parse_json(&json("{}"));
    let clone = cfg.clone();
    assert_eq!(cfg, clone);
    let _ = format!("{:?}", cfg);
}

#[test]
fn config_option_derives_correctly() {
    let opt = ConfigOption::Preset;
    let clone = opt.clone();
    assert_eq!(opt, clone);
    let _ = format!("{:?}", opt);
}

#[test]
fn skip_reason_derives_correctly() {
    let reason = SkipReason::ComputedValue;
    let clone = reason.clone();
    assert_eq!(reason, clone);
    let _ = format!("{:?}", reason);
}

#[test]
fn jest_config_serde_roundtrip() {
    let cfg = parse_json(&json(r#"{ "preset": "ts-jest" }"#));
    let serialized = soll_core::json::to_string(&cfg).expect("must serialize");
    let deserialized: JestConfig = serde_json::from_str(&serialized).expect("must deserialize");
    assert_eq!(cfg, deserialized);
}
