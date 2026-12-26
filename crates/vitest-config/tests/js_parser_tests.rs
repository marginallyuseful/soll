//! Integration tests for `parse_js` — the JS/TS vitest.config.{js,ts} extractor.
//!
//! Each test parses a JS/TS source string via oxc and feeds the resulting
//! `Program` to `parse_js`, then asserts on the returned `VitestConfig`.

use soll_vitest_config::{
    parse_js, AliasEntry, ConfigFileRef, ConfigOption, SkipReason, VitestConfig, DEFAULT_EXCLUDE,
    DEFAULT_INCLUDE,
};

// ── helpers ──────────────────────────────────────────────────────────────────

/// Parse a JS/TS source string into a `VitestConfig` via `parse_js`.
///
/// Uses oxc_parser to produce the AST, then feeds it to `parse_js`.
/// Expects a config export pattern to be present in the source; panics otherwise.
fn parse_config(source: &str) -> VitestConfig {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty(), "oxc parse errors: {:?}", ret.errors);
    parse_js(&ret.program).expect("expected a config export pattern in the source")
}

fn default_include() -> Vec<String> {
    DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect()
}

fn default_exclude() -> Vec<String> {
    DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect()
}

fn skipped_projects(cfg: &VitestConfig) -> Vec<&SkipReason> {
    cfg.skipped
        .iter()
        .filter(|s| s.option == "projects")
        .map(|s| &s.reason)
        .collect()
}

/// Filter file_refs by a specific ConfigOption.
fn refs_for(cfg: &VitestConfig, option: ConfigOption) -> Vec<&ConfigFileRef> {
    cfg.file_refs
        .iter()
        .filter(|r| r.option == option)
        .collect()
}

// ═══════════════════════════════════════════════════════════════════════════════
// Export pattern detection (6 patterns + defineConfig wrapper)
// ═══════════════════════════════════════════════════════════════════════════════

// ── Pattern 1: module.exports = { ... } (CJS direct) ────────────────────────

#[test]
fn vitest_js_parser_cjs_direct_object() {
    let cfg = parse_config(r#"module.exports = { test: { setupFiles: ["./setup.ts"] } };"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── Pattern 2: module.exports = { ... } satisfies Config ────────────────────

#[test]
fn vitest_js_parser_cjs_with_satisfies() {
    let cfg = parse_config(
        r#"module.exports = { test: { setupFiles: ["./setup.ts"] } } satisfies Config;"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── Pattern 3: export default { ... } (ESM direct) ──────────────────────────

#[test]
fn vitest_js_parser_esm_direct_object() {
    let cfg = parse_config(r#"export default { test: { setupFiles: ["./setup.ts"] } };"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── Pattern 4: export default { ... } satisfies Config ──────────────────────

#[test]
fn vitest_js_parser_esm_with_satisfies() {
    let cfg = parse_config(
        r#"export default { test: { setupFiles: ["./setup.ts"] } } satisfies Config;"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── Pattern 5: const config = { ... }; export default config; ───────────────

#[test]
fn vitest_js_parser_esm_via_variable() {
    let cfg = parse_config(
        r#"
        const config = { test: { setupFiles: ["./setup.ts"] } };
        export default config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── Pattern 6: const config = { ... }; module.exports = config; ─────────────

#[test]
fn vitest_js_parser_cjs_via_variable() {
    let cfg = parse_config(
        r#"
        const config = { test: { setupFiles: ["./setup.ts"] } };
        module.exports = config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── defineConfig wrapper ────────────────────────────────────────────────────

#[test]
fn vitest_js_parser_define_config_esm() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { setupFiles: ["./setup.ts"] } });"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

#[test]
fn vitest_js_parser_define_config_via_variable() {
    let cfg = parse_config(
        r#"
        const config = defineConfig({ test: { setupFiles: ["./setup.ts"] } });
        export default config;
        "#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

#[test]
fn vitest_js_parser_define_config_cjs() {
    let cfg =
        parse_config(r#"module.exports = defineConfig({ test: { setupFiles: ["./setup.ts"] } });"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ── No matching pattern -> None ─────────────────────────────────────────────

#[test]
fn vitest_js_parser_no_export_returns_none() {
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
// Test property nesting — options must be under `test`
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_test_nesting_required() {
    // setupFiles at root level should NOT be extracted
    let cfg = parse_config(r#"export default { setupFiles: ["./setup.ts"] };"#);
    assert!(
        refs_for(&cfg, ConfigOption::SetupFiles).is_empty(),
        "setupFiles at root level should not be extracted; must be under test"
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// ConfigOption extraction — test sub-object
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_extracts_setup_files() {
    let cfg = parse_config(
        r#"export default defineConfig({ test: { setupFiles: ["./setup-a.ts", "./setup-b.ts"] } });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "./setup-a.ts");
    assert_eq!(refs[1].specifier, "./setup-b.ts");
}

#[test]
fn vitest_js_parser_extracts_global_setup() {
    let cfg = parse_config(
        r#"export default defineConfig({ test: { globalSetup: "./global-setup.ts" } });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::GlobalSetup);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./global-setup.ts");
}

#[test]
fn vitest_js_parser_extracts_snapshot_serializers() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { snapshotSerializers: ["jest-serializer-vue"] }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SnapshotSerializers);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-serializer-vue");
}

#[test]
fn vitest_js_parser_extracts_reporters() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { reporters: ["verbose", "./custom-reporter.ts"] }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::Reporters);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "verbose");
    assert_eq!(refs[1].specifier, "./custom-reporter.ts");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Environment mapping (5 cases)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_environment_node_produces_no_ref() {
    let cfg = parse_config(r#"export default defineConfig({ test: { environment: "node" } });"#);
    // "node" is built into Vitest — no external edge needed
    assert!(
        refs_for(&cfg, ConfigOption::Environment).is_empty(),
        "environment 'node' should produce no ConfigFileRef"
    );
}

#[test]
fn vitest_js_parser_environment_jsdom() {
    let cfg = parse_config(r#"export default defineConfig({ test: { environment: "jsdom" } });"#);
    let refs = refs_for(&cfg, ConfigOption::Environment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jsdom");
}

#[test]
fn vitest_js_parser_environment_happy_dom() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { environment: "happy-dom" } });"#);
    let refs = refs_for(&cfg, ConfigOption::Environment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "happy-dom");
}

#[test]
fn vitest_js_parser_environment_edge_runtime() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { environment: "edge-runtime" } });"#);
    let refs = refs_for(&cfg, ConfigOption::Environment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "@edge-runtime/vm");
}

#[test]
fn vitest_js_parser_environment_custom() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { environment: "miniflare" } });"#);
    let refs = refs_for(&cfg, ConfigOption::Environment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "vitest-environment-miniflare");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Include / exclude defaults
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_default_include_when_absent() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { setupFiles: ["./setup.ts"] } });"#);
    let expected: Vec<String> = DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect();
    assert_eq!(cfg.include, expected);
}

#[test]
fn vitest_js_parser_default_exclude_when_absent() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { setupFiles: ["./setup.ts"] } });"#);
    assert_eq!(cfg.exclude, default_exclude());
}

#[test]
fn vitest_js_parser_custom_include_keeps_default_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({ test: { include: ["src/**/*.test.ts"] } });"#,
    );
    assert_eq!(cfg.exclude, default_exclude());
}

#[test]
fn vitest_js_parser_custom_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { include: ["src/**/*.test.ts"] }
        });"#,
    );
    assert_eq!(cfg.include, vec!["src/**/*.test.ts".to_string()]);
}

#[test]
fn vitest_js_parser_custom_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { exclude: ["node_modules/**", "dist/**"] }
        });"#,
    );
    assert_eq!(
        cfg.exclude,
        vec!["node_modules/**".to_string(), "dist/**".to_string()]
    );
}

#[test]
fn vitest_js_parser_include_source() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { includeSource: ["src/**/*.ts"] }
        });"#,
    );
    assert_eq!(cfg.include_source, vec!["src/**/*.ts".to_string()]);
}

// ═══════════════════════════════════════════════════════════════════════════════
// Nested coverage extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_coverage_provider() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { coverage: { provider: "istanbul" } }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::CoverageProvider);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "istanbul");
}

#[test]
fn vitest_js_parser_coverage_reporter() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { coverage: { reporter: ["lcov", "html"] } }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::CoverageReporter);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "lcov");
    assert_eq!(refs[1].specifier, "html");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Nested typecheck extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_typecheck_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { typecheck: { include: ["**/*.test-d.ts"] } }
        });"#,
    );
    assert_eq!(cfg.typecheck_include, vec!["**/*.test-d.ts".to_string()]);
}

#[test]
fn vitest_js_parser_typecheck_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { typecheck: { exclude: ["node_modules/**"] } }
        });"#,
    );
    assert_eq!(cfg.typecheck_exclude, vec!["node_modules/**".to_string()]);
}

#[test]
fn vitest_js_parser_typecheck_checker() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { typecheck: { checker: "vue-tsc" } }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::TypecheckChecker);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "vue-tsc");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Nested benchmark extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_benchmark_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { benchmark: { include: ["**/*.bench.ts"] } }
        });"#,
    );
    assert_eq!(cfg.benchmark_include, vec!["**/*.bench.ts".to_string()]);
}

#[test]
fn vitest_js_parser_benchmark_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { benchmark: { exclude: ["node_modules/**"] } }
        });"#,
    );
    assert_eq!(cfg.benchmark_exclude, vec!["node_modules/**".to_string()]);
}

// ═══════════════════════════════════════════════════════════════════════════════
// Nested browser extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_browser_provider() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { browser: { provider: "playwright" } }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::BrowserProvider);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "playwright");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Alias extraction — object form (resolve.alias)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_resolve_alias_object_form() {
    let cfg = parse_config(
        r#"export default defineConfig({
            resolve: {
                alias: {
                    "@app": "./src",
                    "@utils": "./src/utils"
                }
            }
        });"#,
    );
    assert_eq!(cfg.resolve_aliases.len(), 2);
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@app".to_string(),
        replacement: "./src".to_string(),
    }));
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@utils".to_string(),
        replacement: "./src/utils".to_string(),
    }));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Alias extraction — array form (resolve.alias)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_resolve_alias_array_form() {
    let cfg = parse_config(
        r#"export default defineConfig({
            resolve: {
                alias: [
                    { find: "@app", replacement: "./src" },
                    { find: "@utils", replacement: "./src/utils" }
                ]
            }
        });"#,
    );
    assert_eq!(cfg.resolve_aliases.len(), 2);
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@app".to_string(),
        replacement: "./src".to_string(),
    }));
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@utils".to_string(),
        replacement: "./src/utils".to_string(),
    }));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Alias extraction — test.alias (separate from resolve.alias)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_test_alias_object_form() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                alias: {
                    "@test-utils": "./test/utils"
                }
            }
        });"#,
    );
    assert_eq!(cfg.test_aliases.len(), 1);
    assert_eq!(
        cfg.test_aliases[0],
        AliasEntry {
            find: "@test-utils".to_string(),
            replacement: "./test/utils".to_string(),
        }
    );
}

#[test]
fn vitest_js_parser_test_alias_array_form() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                alias: [
                    { find: "@test-utils", replacement: "./test/utils" }
                ]
            }
        });"#,
    );
    assert_eq!(cfg.test_aliases.len(), 1);
    assert_eq!(
        cfg.test_aliases[0],
        AliasEntry {
            find: "@test-utils".to_string(),
            replacement: "./test/utils".to_string(),
        }
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Skip reasons
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_skips_spread_in_top_level_object() {
    let cfg = parse_config(
        r#"
        const base = {};
        export default defineConfig({ ...base, test: { setupFiles: ["./setup.ts"] } });
        "#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.reason == SkipReason::SpreadElement));
    // The setupFiles should still be extracted
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
}

#[test]
fn vitest_js_parser_skips_template_literal_value() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { globalSetup: `${dir}/global-setup.ts` }
        });"#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "globalSetup" && s.reason == SkipReason::TemplateLiteral }));
}

#[test]
fn vitest_js_parser_skips_computed_value() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { globalSetup: getSetup() }
        });"#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "globalSetup" && s.reason == SkipReason::ComputedValue }));
}

#[test]
fn vitest_js_parser_skips_non_static_array_element() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { setupFiles: [getFile()] }
        });"#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| { s.option == "setupFiles" && s.reason == SkipReason::NonStaticArray }));
}

#[test]
fn vitest_js_parser_skips_spread_in_array() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { setupFiles: [...baseFiles, "./extra.ts"] }
        });"#,
    );
    assert!(cfg
        .skipped
        .iter()
        .any(|s| s.option == "setupFiles" && s.reason == SkipReason::SpreadElement));
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./extra.ts");
}

// ═══════════════════════════════════════════════════════════════════════════════
// require.resolve() support
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_require_resolve_in_string_key() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { globalSetup: require.resolve("./global-setup.ts") }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::GlobalSetup);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./global-setup.ts");
}

#[test]
fn vitest_js_parser_require_resolve_in_array() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { setupFiles: [require.resolve("./setup.ts")] }
        });"#,
    );
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Plain template literal extraction
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_plain_template_literal_extracted() {
    let cfg = parse_config(
        "export default defineConfig({ test: { globalSetup: `./global-setup.ts` } });",
    );
    let refs = refs_for(&cfg, ConfigOption::GlobalSetup);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./global-setup.ts");
    assert!(cfg.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// Edge cases
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_empty_object_export() {
    let cfg = parse_config(r#"export default {};"#);
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.skipped.is_empty());
    // defaults still applied
    let expected: Vec<String> = DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect();
    assert_eq!(cfg.include, expected);
}

#[test]
fn vitest_js_parser_unknown_keys_silently_ignored() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { maxConcurrency: 10, bail: 1 } });"#);
    assert!(cfg.file_refs.is_empty());
    assert!(cfg.skipped.is_empty());
}

#[test]
fn vitest_js_parser_named_export_not_default_returns_none() {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let source = r#"export const config = { test: { globalSetup: "./setup.ts" } };"#;
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty());
    let result = parse_js(&ret.program);
    assert!(
        result.is_none(),
        "named export (not default) should return None"
    );
}

#[test]
fn vitest_js_parser_ts_as_expression() {
    let cfg = parse_config(r#"export default { test: { setupFiles: ["./setup.ts"] } } as Config;"#);
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./setup.ts");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Comprehensive config (all keys in one config)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_full_config() {
    let cfg = parse_config(
        r#"
        export default defineConfig({
            resolve: {
                alias: {
                    "@app": "./src",
                    "@utils": "./src/utils"
                }
            },
            test: {
                setupFiles: ["./setup-a.ts", "./setup-b.ts"],
                globalSetup: "./global-setup.ts",
                environment: "jsdom",
                snapshotSerializers: ["jest-serializer-vue"],
                reporters: ["verbose"],
                include: ["src/**/*.test.ts"],
                exclude: ["node_modules/**"],
                includeSource: ["src/**/*.ts"],
                alias: {
                    "@test-utils": "./test/utils"
                },
                coverage: {
                    provider: "istanbul",
                    reporter: ["lcov", "html"]
                },
                typecheck: {
                    include: ["**/*.test-d.ts"],
                    exclude: ["**/fixtures/**"],
                    checker: "vue-tsc"
                },
                benchmark: {
                    include: ["**/*.bench.ts"],
                    exclude: ["**/node_modules/**"]
                },
                browser: {
                    provider: "playwright"
                }
            }
        });
        "#,
    );

    // setupFiles
    let refs = refs_for(&cfg, ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].specifier, "./setup-a.ts");
    assert_eq!(refs[1].specifier, "./setup-b.ts");

    // globalSetup
    let refs = refs_for(&cfg, ConfigOption::GlobalSetup);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./global-setup.ts");

    // environment
    let refs = refs_for(&cfg, ConfigOption::Environment);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jsdom");

    // snapshotSerializers
    let refs = refs_for(&cfg, ConfigOption::SnapshotSerializers);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "jest-serializer-vue");

    // reporters
    let refs = refs_for(&cfg, ConfigOption::Reporters);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "verbose");

    // include
    assert_eq!(cfg.include, vec!["src/**/*.test.ts".to_string()]);

    // exclude
    assert_eq!(cfg.exclude, vec!["node_modules/**".to_string()]);

    // includeSource
    assert_eq!(cfg.include_source, vec!["src/**/*.ts".to_string()]);

    // resolve aliases
    assert_eq!(cfg.resolve_aliases.len(), 2);
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@app".to_string(),
        replacement: "./src".to_string(),
    }));
    assert!(cfg.resolve_aliases.contains(&AliasEntry {
        find: "@utils".to_string(),
        replacement: "./src/utils".to_string(),
    }));

    // test aliases
    assert_eq!(cfg.test_aliases.len(), 1);
    assert_eq!(
        cfg.test_aliases[0],
        AliasEntry {
            find: "@test-utils".to_string(),
            replacement: "./test/utils".to_string(),
        }
    );

    // coverage
    let refs = refs_for(&cfg, ConfigOption::CoverageProvider);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "istanbul");
    let refs = refs_for(&cfg, ConfigOption::CoverageReporter);
    assert_eq!(refs.len(), 2);

    // typecheck
    assert_eq!(cfg.typecheck_include, vec!["**/*.test-d.ts".to_string()]);
    assert_eq!(cfg.typecheck_exclude, vec!["**/fixtures/**".to_string()]);
    let refs = refs_for(&cfg, ConfigOption::TypecheckChecker);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "vue-tsc");

    // benchmark
    assert_eq!(cfg.benchmark_include, vec!["**/*.bench.ts".to_string()]);
    assert_eq!(
        cfg.benchmark_exclude,
        vec!["**/node_modules/**".to_string()]
    );

    // browser
    let refs = refs_for(&cfg, ConfigOption::BrowserProvider);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "playwright");
}

// ═══════════════════════════════════════════════════════════════════════════════
// test.projects
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_js_parser_projects_absent_gives_no_projects() {
    let cfg = parse_config(r#"export default defineConfig({ test: { globals: true } });"#);
    assert!(cfg.projects.is_empty());
}

#[test]
fn vitest_js_parser_projects_inline_objects_keep_their_own_include_and_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { include: ["app/**/*.check.ts"] } },
                    { test: { exclude: ["scene/skip/**"] } },
                ],
            },
        });"#,
    );
    assert_eq!(cfg.projects.len(), 2);
    assert_eq!(
        cfg.projects[0].include,
        vec!["app/**/*.check.ts".to_string()]
    );
    assert_eq!(cfg.projects[0].exclude, default_exclude());
    assert_eq!(cfg.projects[1].include, default_include());
    assert_eq!(cfg.projects[1].exclude, vec!["scene/skip/**".to_string()]);
    assert!(cfg.skipped.is_empty());
}

#[test]
fn vitest_js_parser_projects_read_setup_files_of_each_project() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { projects: [{ test: { setupFiles: ["./scene/setup.ts"] } }] },
        });"#,
    );
    let refs = refs_for(&cfg.projects[0], ConfigOption::SetupFiles);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].specifier, "./scene/setup.ts");
}

#[test]
fn vitest_js_parser_projects_read_define_project_calls() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [defineProject({ test: { include: ["app/**/*.check.ts"] } })],
            },
        });"#,
    );
    assert_eq!(cfg.projects.len(), 1);
    assert_eq!(
        cfg.projects[0].include,
        vec!["app/**/*.check.ts".to_string()]
    );
    assert!(cfg.skipped.is_empty());
}

#[test]
fn vitest_js_parser_projects_unreadable_entries_fall_back_to_default_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { projects: ["packages/*", ...shared, makeProject("scene")] },
        });"#,
    );
    assert_eq!(cfg.projects.len(), 3);
    for project in &cfg.projects {
        assert_eq!(project.include, default_include());
        assert_eq!(project.exclude, default_exclude());
    }
    assert_eq!(
        skipped_projects(&cfg),
        vec![
            &SkipReason::ProjectPath,
            &SkipReason::SpreadElement,
            &SkipReason::ComputedValue,
        ]
    );
}

#[test]
fn vitest_js_parser_projects_computed_value_falls_back_to_one_default_project() {
    let cfg =
        parse_config(r#"export default defineConfig({ test: { projects: buildProjects() } });"#);
    assert_eq!(cfg.projects.len(), 1);
    assert_eq!(cfg.projects[0].include, default_include());
    assert_eq!(skipped_projects(&cfg), vec![&SkipReason::ComputedValue]);
}

#[test]
fn vitest_js_parser_projects_extends_true_inherits_include_and_exclude_of_the_root() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                exclude: ["src/gen/**"],
                projects: [{ extends: true, test: { name: "node" } }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["src/**/*.check.ts".to_string()]
    );
    assert_eq!(cfg.projects[0].exclude, vec!["src/gen/**".to_string()]);
}

#[test]
fn vitest_js_parser_projects_extends_reads_the_root_include_declared_after_projects() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [{ extends: true }],
                include: ["src/**/*.check.ts"],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["src/**/*.check.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_extends_keeps_the_own_include_and_inherits_the_exclude() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                exclude: ["src/gen/**"],
                projects: [{ extends: true, test: { include: ["app/**/*.test.ts"] } }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["app/**/*.test.ts".to_string()]
    );
    assert_eq!(cfg.projects[0].exclude, vec!["src/gen/**".to_string()]);
}

#[test]
fn vitest_js_parser_projects_extends_path_inherits_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                projects: [{ extends: "./vite.config.ts" }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["src/**/*.check.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_extends_false_does_not_inherit_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                exclude: ["src/gen/**"],
                projects: [{ extends: false }, {}],
            },
        });"#,
    );
    for project in &cfg.projects {
        assert_eq!(project.include, default_include());
        assert_eq!(project.exclude, default_exclude());
    }
}

#[test]
fn vitest_js_parser_projects_root_puts_the_include_under_that_directory() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { root: "./packages/ui", include: ["src/**/*.test.ts", "./lib/*.spec.ts"] } },
                    { test: { dir: "packages/api/", include: ["src/**/*.test.ts"] } },
                ],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "packages/ui/src/**/*.test.ts".to_string(),
            "packages/ui/lib/*.spec.ts".to_string(),
        ]
    );
    assert_eq!(
        cfg.projects[1].include,
        vec!["packages/api/src/**/*.test.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_top_level_root_puts_the_include_under_that_directory() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [{ root: "./packages/ui", test: { include: ["src/**/*.test.ts"] } }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["packages/ui/src/**/*.test.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_root_puts_the_inherited_include_under_that_directory() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                projects: [{ extends: true, test: { root: "./packages/ui" } }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["packages/ui/src/**/*.check.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_root_without_include_keeps_the_default_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { projects: [{ test: { root: "./packages/ui" } }] },
        });"#,
    );
    assert_eq!(cfg.projects[0].include, default_include());
}

#[test]
fn vitest_js_parser_projects_current_directory_root_keeps_the_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: { projects: [{ test: { root: ".", include: ["src/**/*.test.ts"] } }] },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec!["src/**/*.test.ts".to_string()]
    );
}

#[test]
fn vitest_js_parser_projects_computed_root_keeps_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["packages/**/*.test.ts"],
                projects: [
                    { test: { root: resolve(__dirname, "ui"), include: ["src/**/*.test.ts"] } },
                ],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "src/**/*.test.ts".to_string(),
            "**/src/**/*.test.ts".to_string(),
            "packages/**/*.test.ts".to_string(),
        ]
    );
}

#[test]
fn vitest_js_parser_projects_computed_root_matches_the_include_below_any_directory() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { root: resolve(__dirname, "ui"), include: ["./src/**/*.check.ts", "**/*.spec.ts"] } },
                ],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "./src/**/*.check.ts".to_string(),
            "**/*.spec.ts".to_string(),
            "**/src/**/*.check.ts".to_string(),
            DEFAULT_INCLUDE[0].to_string(),
        ]
    );
}

#[test]
fn vitest_js_parser_projects_computed_root_matches_the_inherited_include_below_any_directory() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["src/**/*.check.ts"],
                projects: [{ extends: true, test: { root: resolve(__dirname, "ui") } }],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "src/**/*.check.ts".to_string(),
            "**/src/**/*.check.ts".to_string(),
        ]
    );
}

#[test]
fn vitest_js_parser_projects_two_base_directories_keep_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["packages/**/*.test.ts"],
                projects: [
                    { root: "./a", test: { root: "./b", include: ["src/**/*.test.ts"] } },
                ],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "src/**/*.test.ts".to_string(),
            "**/src/**/*.test.ts".to_string(),
            "packages/**/*.test.ts".to_string(),
        ]
    );
}

#[test]
fn vitest_js_parser_projects_include_outside_the_root_keeps_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["packages/**/*.test.ts"],
                projects: [
                    { test: { root: "./packages/ui", include: ["../shared/**/*.test.ts"] } },
                ],
            },
        });"#,
    );
    assert_eq!(
        cfg.projects[0].include,
        vec![
            "../shared/**/*.test.ts".to_string(),
            "**/shared/**/*.test.ts".to_string(),
            "packages/**/*.test.ts".to_string(),
        ]
    );
}

#[test]
fn vitest_js_parser_projects_unreadable_entries_keep_the_root_include() {
    let cfg = parse_config(
        r#"export default defineConfig({
            test: {
                include: ["packages/**/*.check.ts"],
                projects: ["packages/*", ...shared, makeProject("scene")],
            },
        });"#,
    );
    assert_eq!(cfg.projects.len(), 3);
    for project in &cfg.projects {
        assert_eq!(
            project.include,
            vec![
                DEFAULT_INCLUDE[0].to_string(),
                "packages/**/*.check.ts".to_string(),
            ]
        );
    }
}

// ── excludes of alternative returns ─────────────────────────────────────────

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn exclude_of_one_if_return_does_not_reach_the_include_of_another() {
    let cfg = parse_config(
        r#"export default defineConfig(({ mode }) => {
  if (mode) { return { test: { typecheck: { include: ["tc/**"] }, benchmark: { include: ["bn/**"] } } }; }
  if (!mode) { return { test: { typecheck: { exclude: ["tc/**"] }, benchmark: { exclude: ["bn/**"] } } }; }
  return {};
});"#,
    );
    assert_eq!(cfg.typecheck_include, strings(&["tc/**"]));
    assert!(
        cfg.typecheck_exclude.is_empty(),
        "{:?}",
        cfg.typecheck_exclude
    );
    assert_eq!(cfg.benchmark_include, strings(&["bn/**"]));
    assert!(
        cfg.benchmark_exclude.is_empty(),
        "{:?}",
        cfg.benchmark_exclude
    );
}

#[test]
fn exclude_of_a_loop_return_does_not_reach_the_include_of_an_if_return() {
    let cfg = parse_config(
        r#"export default defineConfig(({ mode }) => {
  if (mode) { return { test: { typecheck: { include: ["tc/**"] } } }; }
  for (const item of [1]) { return { test: { typecheck: { exclude: ["tc/**"] } } }; }
  return {};
});"#,
    );
    assert!(
        cfg.typecheck_exclude.is_empty(),
        "{:?}",
        cfg.typecheck_exclude
    );
}

#[test]
fn exclude_in_every_return_stays_after_the_join() {
    let cfg = parse_config(
        r#"export default defineConfig(({ mode }) => {
  if (mode) { return { test: { typecheck: { exclude: ["a/**", "tc/**"] }, benchmark: { exclude: ["bn/**"] } } }; }
  return { test: { typecheck: { exclude: ["tc/**", "b/**"] }, benchmark: { exclude: ["bn/**"] } } };
});"#,
    );
    assert_eq!(cfg.typecheck_exclude, strings(&["tc/**"]));
    assert_eq!(cfg.benchmark_exclude, strings(&["bn/**"]));
}

#[test]
fn exclude_of_a_function_that_may_return_nothing_is_dropped() {
    let cfg = parse_config(
        r#"export default defineConfig(() => {
  for (const item of [1]) { return { test: { typecheck: { exclude: ["tc/**"] } } }; }
});"#,
    );
    assert!(
        cfg.typecheck_exclude.is_empty(),
        "{:?}",
        cfg.typecheck_exclude
    );
}

#[test]
fn exclude_of_a_function_that_returns_on_every_path_stays() {
    let cfg = parse_config(
        r#"export default defineConfig(({ mode }) => {
  if (mode) { return { test: { typecheck: { exclude: ["tc/**"] } } }; } else { throw new Error("x"); }
});"#,
    );
    assert_eq!(cfg.typecheck_exclude, strings(&["tc/**"]));
}

#[test]
fn exclude_of_a_merge_layer_still_applies_with_the_include_of_another_layer() {
    let cfg = parse_config(
        r#"export default mergeConfig(
  { test: { typecheck: { include: ["tc/**"] } } },
  { test: { typecheck: { exclude: ["tc/**"] } } },
);"#,
    );
    assert_eq!(cfg.typecheck_exclude, strings(&["tc/**"]));
}
