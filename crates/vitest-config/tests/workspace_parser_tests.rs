//! Integration tests for `parse_workspace_js` and `parse_workspace_json` — the
//! Vitest workspace file extractors.
//!
//! Each JS/TS test parses a source string via oxc and feeds the resulting
//! `Program` to `parse_workspace_js`, then asserts on the returned
//! `VitestWorkspace`. JSON tests feed a `serde_json::Value` to
//! `parse_workspace_json`.

use serde_json::json;
use soll_vitest_config::{
    parse_workspace_js, parse_workspace_json, SkipReason, VitestConfig, VitestWorkspace,
    DEFAULT_EXCLUDE, DEFAULT_INCLUDE,
};

// ── helpers ──────────────────────────────────────────────────────────────────

/// Parse a JS/TS source string into a `VitestWorkspace` via `parse_workspace_js`.
///
/// Uses oxc_parser to produce the AST, then feeds it to `parse_workspace_js`.
/// Expects a workspace export pattern to be present; panics otherwise.
fn parse_workspace(source: &str) -> VitestWorkspace {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty(), "oxc parse errors: {:?}", ret.errors);
    parse_workspace_js(&ret.program).expect("expected a workspace export pattern in the source")
}

/// Return an empty `VitestConfig` with default include globs for comparison.
fn empty_config() -> VitestConfig {
    VitestConfig {
        file_refs: vec![],
        include: DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect(),
        exclude: DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect(),
        include_source: vec![],
        benchmark_include: vec![],
        benchmark_exclude: vec![],
        typecheck_include: vec![],
        typecheck_exclude: vec![],
        resolve_aliases: vec![],
        test_aliases: vec![],
        projects: vec![],
        skipped: vec![],
        scope_uncertain: false,
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — glob-only workspace
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_glob_only() {
    let ws = parse_workspace(r#"export default ["packages/*", "apps/*"];"#);
    assert_eq!(
        ws.project_globs,
        vec!["packages/*".to_string(), "apps/*".to_string()]
    );
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — inline config workspace
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_inline_config() {
    let ws = parse_workspace(
        r#"export default [
            {
                test: {
                    setupFiles: ["./setup.ts"],
                    include: ["src/**/*.test.ts"]
                }
            }
        ];"#,
    );
    assert!(ws.project_globs.is_empty());
    assert_eq!(ws.inline_projects.len(), 1);
    assert_eq!(
        ws.inline_projects[0].include,
        vec!["src/**/*.test.ts".to_string()]
    );
    assert_eq!(ws.inline_projects[0].file_refs.len(), 1);
    assert_eq!(ws.inline_projects[0].file_refs[0].specifier, "./setup.ts");
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — mixed workspace (globs + inline configs)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_mixed() {
    let ws = parse_workspace(
        r#"export default [
            "packages/*",
            {
                test: {
                    include: ["e2e/**/*.test.ts"]
                }
            },
            "apps/*"
        ];"#,
    );
    assert_eq!(
        ws.project_globs,
        vec!["packages/*".to_string(), "apps/*".to_string()]
    );
    assert_eq!(ws.inline_projects.len(), 1);
    assert_eq!(
        ws.inline_projects[0].include,
        vec!["e2e/**/*.test.ts".to_string()]
    );
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — empty workspace
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_empty_array() {
    let ws = parse_workspace(r#"export default [];"#);
    assert!(ws.project_globs.is_empty());
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — defineWorkspace wrapper
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_define_workspace_wrapper() {
    let ws = parse_workspace(r#"export default defineWorkspace(["packages/*", "apps/*"]);"#);
    assert_eq!(
        ws.project_globs,
        vec!["packages/*".to_string(), "apps/*".to_string()]
    );
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

#[test]
fn vitest_workspace_parser_define_workspace_with_inline_config() {
    let ws = parse_workspace(
        r#"export default defineWorkspace([
            "packages/*",
            {
                test: {
                    environment: "jsdom",
                    include: ["browser/**/*.test.ts"]
                }
            }
        ]);"#,
    );
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
    assert_eq!(ws.inline_projects.len(), 1);
    assert_eq!(
        ws.inline_projects[0].include,
        vec!["browser/**/*.test.ts".to_string()]
    );
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — CJS patterns
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_cjs_direct_array() {
    let ws = parse_workspace(r#"module.exports = ["packages/*"];"#);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
}

#[test]
fn vitest_workspace_parser_cjs_define_workspace() {
    let ws = parse_workspace(r#"module.exports = defineWorkspace(["packages/*"]);"#);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — non-extractable elements produce SkippedConfigKey
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_skips_computed_element() {
    let ws = parse_workspace(r#"export default ["packages/*", getProjects()];"#);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
    assert!(ws.inline_projects.is_empty());
    assert_eq!(ws.skipped.len(), 1);
    assert_eq!(ws.skipped[0].option, "workspace_entry");
    assert_eq!(ws.skipped[0].reason, SkipReason::ComputedValue);
}

#[test]
fn vitest_workspace_parser_skips_spread_element() {
    let ws = parse_workspace(r#"export default [...baseProjects, "packages/*"];"#);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
    assert_eq!(ws.skipped.len(), 1);
    assert_eq!(ws.skipped[0].reason, SkipReason::SpreadElement);
}

#[test]
fn vitest_workspace_parser_skips_template_literal() {
    let ws = parse_workspace(r#"export default [`${dir}/packages/*`];"#);
    assert!(ws.project_globs.is_empty());
    assert_eq!(ws.skipped.len(), 1);
    assert_eq!(ws.skipped[0].reason, SkipReason::TemplateLiteral);
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — no export returns None
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_no_export_returns_none() {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, "const x = 42;", source_type).parse();
    assert!(ret.errors.is_empty());
    let result = parse_workspace_js(&ret.program);
    assert!(
        result.is_none(),
        "files without a workspace export pattern should return None"
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — inline project gets default include
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_inline_project_default_include() {
    let ws = parse_workspace(
        r#"export default [
            {
                test: {
                    setupFiles: ["./setup.ts"]
                }
            }
        ];"#,
    );
    assert_eq!(ws.inline_projects.len(), 1);
    let expected_include: Vec<String> = DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect();
    assert_eq!(ws.inline_projects[0].include, expected_include);
}

// ═══════════════════════════════════════════════════════════════════════════════
// JS/TS workspace parser — variable binding
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_via_variable() {
    let ws = parse_workspace(
        r#"
        const projects = ["packages/*", "apps/*"];
        export default projects;
        "#,
    );
    assert_eq!(
        ws.project_globs,
        vec!["packages/*".to_string(), "apps/*".to_string()]
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — array of strings
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_glob_array() {
    let value = json!(["packages/*", "apps/*"]);
    let ws = parse_workspace_json(&value);
    assert_eq!(
        ws.project_globs,
        vec!["packages/*".to_string(), "apps/*".to_string()]
    );
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — array with inline config objects
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_inline_config() {
    let value = json!([
        "packages/*",
        {
            "test": {
                "include": ["e2e/**/*.test.ts"]
            }
        }
    ]);
    let ws = parse_workspace_json(&value);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
    assert_eq!(ws.inline_projects.len(), 1);
    assert_eq!(
        ws.inline_projects[0].include,
        vec!["e2e/**/*.test.ts".to_string()]
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — empty array
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_empty_array() {
    let value = json!([]);
    let ws = parse_workspace_json(&value);
    assert!(ws.project_globs.is_empty());
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — non-array top-level value
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_non_array_returns_empty() {
    let value = json!({ "packages": ["apps/*"] });
    let ws = parse_workspace_json(&value);
    assert!(ws.project_globs.is_empty());
    assert!(ws.inline_projects.is_empty());
    assert!(ws.skipped.is_empty());
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — non-extractable elements
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_non_extractable_element() {
    let value = json!(["packages/*", 42, true, null]);
    let ws = parse_workspace_json(&value);
    assert_eq!(ws.project_globs, vec!["packages/*".to_string()]);
    assert!(ws.inline_projects.is_empty());
    assert_eq!(ws.skipped.len(), 3);
    for skip in &ws.skipped {
        assert_eq!(skip.option, "workspace_entry");
        assert_eq!(skip.reason, SkipReason::ComputedValue);
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — inline config with setupFiles
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_inline_config_with_setup_files() {
    let value = json!([
        {
            "test": {
                "setupFiles": ["./setup.ts"],
                "include": ["src/**/*.test.ts"]
            }
        }
    ]);
    let ws = parse_workspace_json(&value);
    assert!(ws.project_globs.is_empty());
    assert_eq!(ws.inline_projects.len(), 1);
    assert_eq!(
        ws.inline_projects[0].include,
        vec!["src/**/*.test.ts".to_string()]
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// JSON workspace parser — inline config gets default include
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn vitest_workspace_parser_json_inline_config_default_include() {
    let value = json!([
        {
            "test": {
                "setupFiles": ["./setup.ts"]
            }
        }
    ]);
    let ws = parse_workspace_json(&value);
    assert_eq!(ws.inline_projects.len(), 1);
    let expected: VitestConfig = empty_config();
    assert_eq!(ws.inline_projects[0].include, expected.include);
    assert_eq!(ws.inline_projects[0].exclude, expected.exclude);
}
