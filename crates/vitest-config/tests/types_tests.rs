//! Tests for the public types in `soll-vitest-config`.
//!
//! Covers serde roundtrip serialization for every exported type and
//! validates the default include constant.

use soll_vitest_config::{
    AliasEntry, ConfigFileRef, ConfigOption, SkipReason, SkippedConfigKey, VitestConfig,
    VitestWorkspace, DEFAULT_EXCLUDE, DEFAULT_INCLUDE,
};

// ── DEFAULT_INCLUDE ───────────────────────────────────────────────────────────

#[test]
fn vitest_config_types_default_include_contains_test_glob() {
    assert!(
        DEFAULT_INCLUDE.iter().any(|p| p.contains("{test,spec}")),
        "DEFAULT_INCLUDE must contain a {{test,spec}} glob"
    );
}

#[test]
fn vitest_config_types_default_include_covers_all_script_extensions() {
    let joined = DEFAULT_INCLUDE.join(",");
    assert!(
        joined.contains("?(c|m)"),
        "DEFAULT_INCLUDE must cover cjs, mjs, cts and mts files"
    );
    assert!(
        joined.contains("[jt]s"),
        "DEFAULT_INCLUDE must cover JavaScript and TypeScript files"
    );
    assert!(
        joined.contains("?(x)"),
        "DEFAULT_INCLUDE must cover jsx and tsx files"
    );
}

#[test]
fn vitest_config_types_default_include_exact_values() {
    // Pin the exact default patterns so accidental changes are caught.
    assert_eq!(DEFAULT_INCLUDE, &["**/*.{test,spec}.?(c|m)[jt]s?(x)"]);
}

#[test]
fn vitest_config_types_default_exclude_exact_values() {
    assert_eq!(
        DEFAULT_EXCLUDE,
        &[
            "**/node_modules/**",
            "**/dist/**",
            "**/cypress/**",
            "**/.{idea,git,cache,output,temp}/**",
            "**/{karma,rollup,webpack,vite,vitest,jest,ava,babel,nyc,cypress,tsup,build,eslint,prettier}.config.*",
        ]
    );
}

// ── SkipReason roundtrip ──────────────────────────────────────────────────────

#[test]
fn vitest_config_types_skip_reason_roundtrip_computed_value() {
    let reason = SkipReason::ComputedValue;
    let json = serde_json::to_string(&reason).expect("serialize SkipReason::ComputedValue");
    let back: SkipReason =
        serde_json::from_str(&json).expect("deserialize SkipReason::ComputedValue");
    assert_eq!(reason, back);
}

#[test]
fn vitest_config_types_skip_reason_roundtrip_spread_element() {
    let reason = SkipReason::SpreadElement;
    let json = serde_json::to_string(&reason).expect("serialize SkipReason::SpreadElement");
    let back: SkipReason =
        serde_json::from_str(&json).expect("deserialize SkipReason::SpreadElement");
    assert_eq!(reason, back);
}

#[test]
fn vitest_config_types_skip_reason_roundtrip_template_literal() {
    let reason = SkipReason::TemplateLiteral;
    let json = serde_json::to_string(&reason).expect("serialize SkipReason::TemplateLiteral");
    let back: SkipReason =
        serde_json::from_str(&json).expect("deserialize SkipReason::TemplateLiteral");
    assert_eq!(reason, back);
}

#[test]
fn vitest_config_types_skip_reason_roundtrip_non_static_array() {
    let reason = SkipReason::NonStaticArray;
    let json = serde_json::to_string(&reason).expect("serialize SkipReason::NonStaticArray");
    let back: SkipReason =
        serde_json::from_str(&json).expect("deserialize SkipReason::NonStaticArray");
    assert_eq!(reason, back);
}

// ── ConfigOption roundtrip ────────────────────────────────────────────────────

#[test]
fn vitest_config_types_config_option_roundtrip_all_variants() {
    // Every ConfigOption variant must survive a JSON roundtrip. This test
    // guards against accidentally omitting Serialize/Deserialize on new variants.
    let variants = vec![
        ConfigOption::SetupFiles,
        ConfigOption::GlobalSetup,
        ConfigOption::Environment,
        ConfigOption::SnapshotSerializers,
        ConfigOption::CoverageProvider,
        ConfigOption::CoverageReporter,
        ConfigOption::Reporters,
        ConfigOption::TypecheckChecker,
        ConfigOption::BrowserProvider,
    ];
    for variant in variants {
        let json = serde_json::to_string(&variant).expect("serialize ConfigOption");
        let back: ConfigOption = serde_json::from_str(&json).expect("deserialize ConfigOption");
        assert_eq!(variant, back);
    }
}

// ── SkippedConfigKey roundtrip ────────────────────────────────────────────────

#[test]
fn vitest_config_types_skipped_config_key_roundtrip() {
    let key = SkippedConfigKey {
        option: "setupFiles".to_string(),
        reason: SkipReason::TemplateLiteral,
    };
    let json = serde_json::to_string(&key).expect("serialize SkippedConfigKey");
    let back: SkippedConfigKey = serde_json::from_str(&json).expect("deserialize SkippedConfigKey");
    assert_eq!(key, back);
}

// ── AliasEntry roundtrip ──────────────────────────────────────────────────────

#[test]
fn vitest_config_types_alias_entry_roundtrip() {
    let entry = AliasEntry {
        find: "@app".to_string(),
        replacement: "./src".to_string(),
    };
    let json = serde_json::to_string(&entry).expect("serialize AliasEntry");
    let back: AliasEntry = serde_json::from_str(&json).expect("deserialize AliasEntry");
    assert_eq!(entry, back);
}

// ── ConfigFileRef roundtrip ───────────────────────────────────────────────────

#[test]
fn vitest_config_types_config_file_ref_roundtrip() {
    let file_ref = ConfigFileRef {
        option: ConfigOption::SetupFiles,
        specifier: "./src/setup.ts".to_string(),
    };
    let json = serde_json::to_string(&file_ref).expect("serialize ConfigFileRef");
    let back: ConfigFileRef = serde_json::from_str(&json).expect("deserialize ConfigFileRef");
    assert_eq!(file_ref, back);
}

// ── VitestConfig roundtrip ────────────────────────────────────────────────────

#[test]
fn vitest_config_types_vitest_config_empty_roundtrip() {
    // An empty VitestConfig must survive a JSON roundtrip without data loss.
    let cfg = VitestConfig {
        file_refs: vec![],
        include: vec![],
        exclude: vec![],
        include_source: vec![],
        benchmark_include: vec![],
        benchmark_exclude: vec![],
        typecheck_include: vec![],
        typecheck_exclude: vec![],
        resolve_aliases: vec![],
        test_aliases: vec![],
        projects: vec![],
        skipped: vec![],
    };
    let json = serde_json::to_string(&cfg).expect("serialize empty VitestConfig");
    let back: VitestConfig = serde_json::from_str(&json).expect("deserialize empty VitestConfig");
    assert_eq!(cfg, back);
}

#[test]
fn vitest_config_types_vitest_config_populated_roundtrip() {
    // A fully populated VitestConfig must survive a JSON roundtrip.
    let cfg = VitestConfig {
        file_refs: vec![
            ConfigFileRef {
                option: ConfigOption::SetupFiles,
                specifier: "./src/setup.ts".to_string(),
            },
            ConfigFileRef {
                option: ConfigOption::GlobalSetup,
                specifier: "./global-setup.ts".to_string(),
            },
        ],
        include: vec!["**/*.test.ts".to_string()],
        exclude: vec!["node_modules/**".to_string()],
        include_source: vec!["src/**/*.ts".to_string()],
        benchmark_include: vec!["**/*.bench.ts".to_string()],
        benchmark_exclude: vec!["node_modules/**".to_string()],
        typecheck_include: vec!["**/*.test-d.ts".to_string()],
        typecheck_exclude: vec!["node_modules/**".to_string()],
        resolve_aliases: vec![AliasEntry {
            find: "@app".to_string(),
            replacement: "./src".to_string(),
        }],
        test_aliases: vec![AliasEntry {
            find: "@test-utils".to_string(),
            replacement: "./test/utils".to_string(),
        }],
        projects: vec![VitestConfig {
            file_refs: vec![],
            include: vec!["app/**/*.check.ts".to_string()],
            exclude: vec!["scene/skip/**".to_string()],
            include_source: vec![],
            benchmark_include: vec![],
            benchmark_exclude: vec![],
            typecheck_include: vec![],
            typecheck_exclude: vec![],
            resolve_aliases: vec![],
            test_aliases: vec![],
            projects: vec![],
            skipped: vec![],
        }],
        skipped: vec![SkippedConfigKey {
            option: "projects".to_string(),
            reason: SkipReason::ProjectPath,
        }],
    };
    let json = serde_json::to_string(&cfg).expect("serialize populated VitestConfig");
    let back: VitestConfig =
        serde_json::from_str(&json).expect("deserialize populated VitestConfig");
    assert_eq!(cfg, back);
}

// ── VitestWorkspace roundtrip ─────────────────────────────────────────────────

#[test]
fn vitest_config_types_vitest_workspace_empty_roundtrip() {
    // An empty VitestWorkspace must survive a JSON roundtrip without data loss.
    let ws = VitestWorkspace {
        project_globs: vec![],
        inline_projects: vec![],
        skipped: vec![],
    };
    let json = serde_json::to_string(&ws).expect("serialize empty VitestWorkspace");
    let back: VitestWorkspace =
        serde_json::from_str(&json).expect("deserialize empty VitestWorkspace");
    assert_eq!(ws, back);
}

#[test]
fn vitest_config_types_vitest_workspace_with_globs_roundtrip() {
    // A workspace with project globs and an inline project must survive a roundtrip.
    let ws = VitestWorkspace {
        project_globs: vec!["packages/*".to_string(), "./apps/web".to_string()],
        inline_projects: vec![VitestConfig {
            file_refs: vec![],
            include: vec!["**/*.test.ts".to_string()],
            exclude: vec![],
            include_source: vec![],
            benchmark_include: vec![],
            benchmark_exclude: vec![],
            typecheck_include: vec![],
            typecheck_exclude: vec![],
            resolve_aliases: vec![],
            test_aliases: vec![],
            projects: vec![],
            skipped: vec![],
        }],
        skipped: vec![SkippedConfigKey {
            option: "<spread>".to_string(),
            reason: SkipReason::SpreadElement,
        }],
    };
    let json = serde_json::to_string(&ws).expect("serialize VitestWorkspace with globs");
    let back: VitestWorkspace =
        serde_json::from_str(&json).expect("deserialize VitestWorkspace with globs");
    assert_eq!(ws, back);
}
