//! Integration tests for `parse_js` — the JS/TS jest.config.{js,ts} extractor.
//!
//! Each test parses a JS/TS source string via oxc and feeds the resulting
//! `Program` to `parse_js`, then asserts on the returned `JestConfig`.

use soll_jest_config::{parse_js, ConfigFileRef, ConfigOption, JestConfig, SkipReason};

// ── helpers ──────────────────────────────────────────────────────────────────

/// Parse a JS/TS source string into a `JestConfig` via `parse_js`.
///
/// Uses oxc_parser to produce the AST, then feeds it to `parse_js`.
/// Expects a config export pattern to be present in the source; panics otherwise.
fn parse_config(source: &str) -> JestConfig {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty(), "oxc parse errors: {:?}", ret.errors);
    parse_js(&ret.program).expect("expected a config export pattern in the source")
}

fn refs_for(cfg: &JestConfig, option: ConfigOption) -> Vec<&ConfigFileRef> {
    cfg.file_refs
        .iter()
        .filter(|r| r.option == option)
        .collect()
}

// ═══════════════════════════════════════════════════════════════════════════════
// Export pattern detection
// ═══════════════════════════════════════════════════════════════════════════════

// ── Pattern 1: module.exports = { ... } (CJS direct) ────────────────────────

#[test]
fn cjs_direct_object() {
    let cfg = parse_config(r#"module.exports = { preset: "ts-jest" };"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── Pattern 2: module.exports = { ... } satisfies Config ────────────────────

#[test]
fn cjs_with_satisfies() {
    let cfg = parse_config(r#"module.exports = { preset: "ts-jest" } satisfies Config;"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── Pattern 3: export default { ... } (ESM direct) ──────────────────────────

#[test]
fn esm_direct_object() {
    let cfg = parse_config(r#"export default { preset: "ts-jest" };"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── Pattern 4: export default { ... } satisfies Config ──────────────────────

#[test]
fn esm_with_satisfies() {
    let cfg = parse_config(r#"export default { preset: "ts-jest" } satisfies Config;"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── Pattern 5: const config = { ... }; export default config; ───────────────

#[test]
fn esm_via_variable() {
    let cfg = parse_config(
        r#"
        const config = { preset: "ts-jest" };
        export default config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── Pattern 6: const config = { ... }; module.exports = config; ─────────────

#[test]
fn cjs_via_variable() {
    let cfg = parse_config(
        r#"
        const config = { preset: "ts-jest" };
        module.exports = config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

// ── No matching pattern → None ──────────────────────────────────────────────

#[test]
fn no_export_returns_none() {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, "const x = 42;", source_type).parse();
    assert!(ret.errors.is_empty());
    let result = parse_js(&ret.program);
    assert!(
        result.is_none(),
        "files without a config export pattern should return None"
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Single-string config keys
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn extracts_preset() {
    let cfg = parse_config(r#"module.exports = { preset: "ts-jest" };"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn extracts_global_setup() {
    let cfg = parse_config(r#"module.exports = { globalSetup: "./setup.js" };"#);
    let refs = refs_for(&cfg, ConfigOption::GlobalSetup);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.js");
}

#[test]
fn extracts_global_teardown() {
    let cfg = parse_config(r#"module.exports = { globalTeardown: "./teardown.js" };"#);
    let refs = refs_for(&cfg, ConfigOption::GlobalTeardown);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./teardown.js");
}

#[test]
fn extracts_resolver() {
    let cfg = parse_config(r#"module.exports = { resolver: "jest-pnp-resolver" };"#);
    let refs = refs_for(&cfg, ConfigOption::Resolver);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-pnp-resolver");
}

#[test]
fn extracts_test_runner() {
    let cfg = parse_config(r#"module.exports = { testRunner: "jasmine2" };"#);
    let refs = refs_for(&cfg, ConfigOption::TestRunner);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jasmine2");
}

#[test]
fn extracts_runner() {
    let cfg = parse_config(r#"module.exports = { runner: "jest-runner-eslint" };"#);
    let refs = refs_for(&cfg, ConfigOption::Runner);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-runner-eslint");
}

#[test]
fn extracts_snapshot_resolver() {
    let cfg = parse_config(r#"module.exports = { snapshotResolver: "./snap-res.js" };"#);
    let refs = refs_for(&cfg, ConfigOption::SnapshotResolver);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./snap-res.js");
}

#[test]
fn extracts_dependency_extractor() {
    let cfg = parse_config(r#"module.exports = { dependencyExtractor: "./dep-ext.js" };"#);
    let refs = refs_for(&cfg, ConfigOption::DependencyExtractor);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./dep-ext.js");
}

#[test]
fn extracts_test_results_processor() {
    let cfg = parse_config(r#"module.exports = { testResultsProcessor: "jest-junit" };"#);
    let refs = refs_for(&cfg, ConfigOption::TestResultsProcessor);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-junit");
}

#[test]
fn extracts_prettier_path() {
    let cfg = parse_config(r#"module.exports = { prettierPath: "prettier" };"#);
    let refs = refs_for(&cfg, ConfigOption::PrettierPath);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "prettier");
}

// ═══════════════════════════════════════════════════════════════════════════════
// testEnvironment (with built-in shorthand mapping)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn maps_node_shorthand() {
    let cfg = parse_config(r#"module.exports = { testEnvironment: "node" };"#);
    let refs = refs_for(&cfg, ConfigOption::TestEnvironment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-environment-node");
}

#[test]
fn maps_jsdom_shorthand() {
    let cfg = parse_config(r#"module.exports = { testEnvironment: "jsdom" };"#);
    let refs = refs_for(&cfg, ConfigOption::TestEnvironment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-environment-jsdom");
}

#[test]
fn preserves_custom_test_environment() {
    let cfg = parse_config(r#"module.exports = { testEnvironment: "@jest/environment-custom" };"#);
    let refs = refs_for(&cfg, ConfigOption::TestEnvironment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@jest/environment-custom");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Array-of-strings keys
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn extracts_setup_files_array() {
    let cfg = parse_config(r#"module.exports = { setupFiles: ["./setup-a.js", "./setup-b.js"] };"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "./setup-a.js");
    assert_eq!(refs[1].specifier, "./setup-b.js");
}

#[test]
fn extracts_setup_files_after_framework() {
    let cfg = parse_config(
        r#"module.exports = { setupFilesAfterFramework: ["@testing-library/jest-dom"] };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFilesAfterFramework);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@testing-library/jest-dom");
}

#[test]
fn extracts_snapshot_serializers() {
    let cfg =
        parse_config(r#"module.exports = { snapshotSerializers: ["enzyme-to-json/serializer"] };"#);
    let refs = refs_for(&cfg, ConfigOption::SnapshotSerializers);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "enzyme-to-json/serializer");
}

// ═══════════════════════════════════════════════════════════════════════════════
// require.resolve() support
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn require_resolve_in_string_key() {
    let cfg = parse_config(r#"module.exports = { preset: require.resolve("ts-jest") };"#);
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn require_resolve_in_array() {
    let cfg = parse_config(r#"module.exports = { setupFiles: [require.resolve("./setup.js")] };"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.js");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Transform object
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn transform_string_value() {
    let cfg = parse_config(
        r#"module.exports = {
            transform: {
                "^.+\\.tsx?$": "ts-jest"
            }
        };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn transform_tuple_value() {
    let cfg = parse_config(
        r#"module.exports = {
            transform: {
                "^.+\\.tsx?$": ["@swc/jest", { jsc: {} }]
            }
        };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@swc/jest");
}

#[test]
fn transform_require_resolve_value() {
    let cfg = parse_config(
        r#"module.exports = {
            transform: {
                "^.+\\.tsx?$": require.resolve("ts-jest")
            }
        };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn transform_tuple_with_require_resolve() {
    let cfg = parse_config(
        r#"module.exports = {
            transform: {
                "^.+\\.tsx?$": [require.resolve("ts-jest"), { jsc: {} }]
            }
        };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn transform_multiple_entries() {
    let cfg = parse_config(
        r#"module.exports = {
            transform: {
                "^.+\\.tsx?$": "ts-jest",
                "^.+\\.svg$": "jest-svg-transformer"
            }
        };"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(refs.len(), 2);
    let specifiers: Vec<&str> = refs.iter().map(|r| r.specifier.as_str()).collect();
    assert!(specifiers.contains(&"ts-jest"));
    assert!(specifiers.contains(&"jest-svg-transformer"));
}

// ═══════════════════════════════════════════════════════════════════════════════
// testMatch / testPathIgnorePatterns
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn extracts_test_match() {
    let cfg = parse_config(r#"module.exports = { testMatch: ["**/*.test.ts"] };"#);
    assert_eq!(cfg.test_match, vec!["**/*.test.ts".to_string()]);
}

#[test]
fn default_test_match_when_absent() {
    let cfg = parse_config(r#"module.exports = { preset: "ts-jest" };"#);
    assert_eq!(
        cfg.test_match,
        vec![
            "**/__tests__/**/*.[jt]s?(x)".to_string(),
            "**/?(*.)+(spec|test).[jt]s?(x)".to_string(),
        ]
    );
}

#[test]
fn extracts_test_path_ignore_patterns() {
    let cfg = parse_config(
        r#"module.exports = { testPathIgnorePatterns: ["/node_modules/", "/dist/"] };"#,
    );
    assert_eq!(
        cfg.test_path_ignore_patterns,
        vec!["/node_modules/".to_string(), "/dist/".to_string()]
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Skip reasons
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn skips_spread_element() {
    let cfg = parse_config(
        r#"
        const base = {};
        module.exports = { ...base, preset: "ts-jest" };
        "#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.reason == SkipReason::SpreadElement));
    // The preset should still be extracted
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn skips_template_literal_value() {
    let cfg = parse_config("module.exports = { preset: `${dir}/ts-jest` };");
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "preset" && s.reason == SkipReason::TemplateLiteral }));
}

#[test]
fn skips_computed_value() {
    let cfg = parse_config(r#"module.exports = { preset: getPreset() };"#);
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "preset" && s.reason == SkipReason::ComputedValue }));
}

#[test]
fn skips_non_static_array_element() {
    let cfg = parse_config(r#"module.exports = { setupFiles: [getFile()] };"#);
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "setupFiles" && s.reason == SkipReason::NonStaticArray }));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Comprehensive config (all keys in one config)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn full_config_cjs() {
    let cfg = parse_config(
        r#"
        module.exports = {
            preset: "ts-jest",
            globalSetup: "./setup.js",
            globalTeardown: "./teardown.js",
            testEnvironment: "node",
            resolver: "jest-pnp-resolver",
            testRunner: "jasmine2",
            runner: "jest-runner-eslint",
            snapshotResolver: "./snap-res.js",
            dependencyExtractor: "./dep-ext.js",
            testResultsProcessor: "jest-junit",
            prettierPath: "prettier",
            setupFiles: ["./setup-a.js"],
            setupFilesAfterFramework: ["@testing-library/jest-dom"],
            snapshotSerializers: ["enzyme-to-json/serializer"],
            transform: {
                "^.+\\.tsx?$": ["@swc/jest", { jsc: {} }],
                "^.+\\.svg$": "jest-svg-transformer"
            },
            testMatch: ["**/*.spec.ts"],
            testPathIgnorePatterns: ["/node_modules/"]
        };
        "#,
    );

    // Single-string keys
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Preset && r.specifier == "ts-jest"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::GlobalSetup && r.specifier == "./setup.js"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::GlobalTeardown && r.specifier == "./teardown.js"));
    assert!(cfg.file_refs.iter().any(
        |r| r.option == ConfigOption::TestEnvironment && r.specifier == "jest-environment-node"
    ));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Resolver && r.specifier == "jest-pnp-resolver"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::TestRunner && r.specifier == "jasmine2"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::Runner && r.specifier == "jest-runner-eslint"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SnapshotResolver && r.specifier == "./snap-res.js"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::DependencyExtractor && r.specifier == "./dep-ext.js"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::TestResultsProcessor && r.specifier == "jest-junit"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::PrettierPath && r.specifier == "prettier"));

    // Array keys
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SetupFiles && r.specifier == "./setup-a.js"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SetupFilesAfterFramework
            && r.specifier == "@testing-library/jest-dom"));
    assert!(cfg
        .file_refs
        .iter()
        .any(|r| r.option == ConfigOption::SnapshotSerializers
            && r.specifier == "enzyme-to-json/serializer"));

    // Transform
    let transform_refs = refs_for(&cfg, ConfigOption::Transform);
    assert_eq!(transform_refs.len(), 2);
    let specifiers: Vec<&str> = transform_refs
        .iter()
        .map(|r| r.specifier.as_str())
        .collect();
    assert!(specifiers.contains(&"@swc/jest"));
    assert!(specifiers.contains(&"jest-svg-transformer"));

    // testMatch
    assert_eq!(cfg.test_match, vec!["**/*.spec.ts".to_string()]);

    // testPathIgnorePatterns
    assert_eq!(
        cfg.test_path_ignore_patterns,
        vec!["/node_modules/".to_string()]
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Edge cases
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn variable_with_satisfies() {
    let cfg = parse_config(
        r#"
        const config = { preset: "ts-jest" } satisfies Config;
        export default config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
}

#[test]
fn empty_object_export() {
    let cfg = parse_config(r#"module.exports = {};"#);
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.skipped.is_empty());
    // defaults still applied
    assert_eq!(cfg.test_match.len(), 2);
}

#[test]
fn unknown_keys_silently_ignored() {
    let cfg = parse_config(r#"module.exports = { verbose: true, bail: 1 };"#);
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// Bug 1: Plain template literal extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn plain_template_literal_extracted_as_static_string() {
    let cfg = parse_config("module.exports = { preset: `ts-jest` };");
    let refs = refs_for(&cfg, ConfigOption::Preset);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "ts-jest");
    assert!(cfg.skipped.is_empty());
}

#[test]
fn interpolated_template_literal_skipped_as_template_literal() {
    let cfg = parse_config("module.exports = { preset: `${dir}/ts-jest` };");
    assert!(cfg.file_refs.is_empty());
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.option == "preset" && s.reason == SkipReason::TemplateLiteral));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Bug 2: Non-array value for array-typed keys
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn non_array_value_for_array_key_produces_skip() {
    let cfg = parse_config(r#"module.exports = { setupFiles: someVariable };"#);
    assert!(cfg.file_refs.is_empty());
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.option == "setupFiles" && s.reason == SkipReason::ComputedValue));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Test gap 3: Spread element inside array value
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn spread_in_array_produces_skip_and_static_elements_extracted() {
    let cfg = parse_config(r#"module.exports = { setupFiles: [...baseFiles, "./extra.ts"] };"#);
    // The spread should produce a SkippedConfigKey with SpreadElement reason
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.option == "setupFiles" && s.reason == SkipReason::SpreadElement));
    // The static string element should still be extracted
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./extra.ts");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Test gap 4: Unrecognized export pattern (named export)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn named_export_not_default_returns_none() {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let source = r#"export const config = { globalSetup: "./setup.ts" };"#;
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty());
    let result = parse_js(&ret.program);
    assert!(
        result.is_none(),
        "named export (not default) should return None — only module.exports and export default are recognized"
    );
}
