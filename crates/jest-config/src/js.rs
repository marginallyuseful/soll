//! JS/TS Jest config parser (`jest.config.js`, `jest.config.ts`).
//!
//! This module walks an oxc AST `Program` to extract Jest configuration from
//! `module.exports` or `export default` object literals. It supports string
//! literals, `require.resolve()` calls, arrays, and transform tuples.
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Dynamic values (computed expressions, template literals, spread elements)
//! are recorded as [`SkippedConfigKey`] entries rather than silently dropped.

use oxc_ast::ast::{Argument, ArrayExpressionElement, Expression, ObjectPropertyKind, Statement};

use crate::types::{
    ConfigFileRef, ConfigOption, JestConfig, SkipReason, SkippedConfigKey, DEFAULT_TEST_MATCH,
};

/// Extract Jest configuration metadata from a parsed JS/TS AST.
///
/// Walks the `program.body` statements looking for config export patterns:
///
/// 1. `module.exports = { ... }` — CJS direct object
/// 2. `module.exports = { ... } satisfies Config` — CJS with TS satisfies
/// 3. `export default { ... }` — ESM direct object
/// 4. `export default { ... } satisfies Config` — ESM with TS satisfies
/// 5. `const config = { ... }; export default config;` — ESM via variable
/// 6. `const config = { ... }; module.exports = config;` — CJS via variable
///
/// Returns `None` when no recognisable config export pattern is found in the
/// AST. This prevents non-config files (regular source files) from producing
/// spurious `JestConfig` annotations when the collector runs on all TypeScript
/// files. When a config export IS found but the object has no keys, returns
/// `Some(empty_config)` with default `testMatch`.
pub fn parse_js<'a>(program: &'a oxc_ast::ast::Program<'a>) -> Option<JestConfig> {
    let config_expr = find_config_expression(program)?;

    let obj = match unwrap_to_object(config_expr) {
        Some(obj) => obj,
        None => return Some(empty_config()),
    };

    Some(extract_from_object(obj))
}

// ── config object detection ──────────────────────────────────────────────────

/// Locate the config expression, resolving single-hop variable bindings.
///
/// Scans all top-level statements for `module.exports = <expr>` or
/// `export default <expr>`. If the found expression is an identifier,
/// resolves it by scanning variable declarations for a matching binding.
/// Returns `None` if no recognizable export pattern is found.
fn find_config_expression<'a, 'b>(
    program: &'b oxc_ast::ast::Program<'a>,
) -> Option<&'b Expression<'a>> {
    let expr = find_raw_config_expression(program)?;

    // If the expression is an identifier, resolve single-hop binding
    if let Expression::Identifier(id) = expr {
        return resolve_identifier(program, id.name.as_str());
    }

    Some(expr)
}

/// Find the raw config expression without resolving identifiers.
///
/// Scans top-level statements for the first `module.exports = <expr>` or
/// `export default <expr>` pattern. Returns the right-hand side expression
/// as-is, without any identifier resolution.
fn find_raw_config_expression<'a, 'b>(
    program: &'b oxc_ast::ast::Program<'a>,
) -> Option<&'b Expression<'a>> {
    for stmt in &program.body {
        // Pattern 1/2/6: module.exports = <expr>
        if let Statement::ExpressionStatement(expr_stmt) = stmt {
            if let Expression::AssignmentExpression(assign) = &expr_stmt.expression {
                if is_module_exports_lhs(&assign.left) {
                    return Some(&assign.right);
                }
            }
        }

        // Pattern 3/4/5: export default <expr>
        if let Statement::ExportDefaultDeclaration(exp) = stmt {
            if let Some(expr) = exp.declaration.as_expression() {
                return Some(expr);
            }
        }
    }
    None
}

/// Check whether an assignment target is `module.exports`.
///
/// Matches the pattern `module.exports` as a static member expression on the
/// left-hand side of an assignment.
fn is_module_exports_lhs(target: &oxc_ast::ast::AssignmentTarget<'_>) -> bool {
    if let oxc_ast::ast::AssignmentTarget::StaticMemberExpression(member) = target {
        if member.property.name.as_str() == "exports" {
            if let Expression::Identifier(id) = &member.object {
                return id.name.as_str() == "module";
            }
        }
    }
    false
}

/// Unwrap an expression to its inner `ObjectExpression`.
///
/// Handles direct `ObjectExpression`, `TSSatisfiesExpression`, and
/// `TSAsExpression` wrappers by recursively peeling type assertion layers.
fn unwrap_to_object<'a, 'b>(
    expr: &'b Expression<'a>,
) -> Option<&'b oxc_ast::ast::ObjectExpression<'a>> {
    match expr {
        Expression::ObjectExpression(obj) => Some(obj),
        Expression::TSSatisfiesExpression(ts) => unwrap_to_object(&ts.expression),
        Expression::TSAsExpression(ts) => unwrap_to_object(&ts.expression),
        _ => None,
    }
}

/// Resolve a single-hop variable binding by scanning top-level statements.
///
/// Looks for `const <name> = <expr>` or `let <name> = <expr>` in the program
/// body and returns the initializer expression. Only resolves one hop —
/// chains like `const a = b; const b = { ... };` are not followed.
fn resolve_identifier<'a, 'b>(
    program: &'b oxc_ast::ast::Program<'a>,
    name: &str,
) -> Option<&'b Expression<'a>> {
    for stmt in &program.body {
        if let Statement::VariableDeclaration(decl) = stmt {
            for declarator in &decl.declarations {
                if let Some(binding_id) = declarator.id.get_binding_identifier() {
                    if binding_id.name.as_str() == name {
                        return declarator.init.as_ref();
                    }
                }
            }
        }
    }
    None
}

// ── config extraction ────────────────────────────────────────────────────────

/// Extract Jest config keys from an object expression into a `JestConfig`.
///
/// Iterates over the object's properties and dispatches to the appropriate
/// extractor based on the property key name. Unknown keys are silently ignored.
fn extract_from_object(obj: &oxc_ast::ast::ObjectExpression<'_>) -> JestConfig {
    let mut file_refs: Vec<ConfigFileRef> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();
    let mut test_match: Option<Vec<String>> = None;
    let mut test_path_ignore_patterns: Vec<String> = Vec::new();
    let mut root_dir: Option<String> = None;

    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(_) => {
                skipped.push(SkippedConfigKey {
                    option: "<spread>".to_string(),
                    reason: SkipReason::SpreadElement,
                });
                continue;
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                let key_name = match p.key.static_name() {
                    Some(name) => name,
                    None => continue, // computed property key — skip silently
                };

                match key_name.as_ref() {
                    // ── single-string keys ───────────────────────────────
                    "preset" => extract_string_valued(
                        &p.value,
                        "preset",
                        ConfigOption::Preset,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "globalSetup" => extract_string_valued(
                        &p.value,
                        "globalSetup",
                        ConfigOption::GlobalSetup,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "globalTeardown" => extract_string_valued(
                        &p.value,
                        "globalTeardown",
                        ConfigOption::GlobalTeardown,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "resolver" => extract_string_valued(
                        &p.value,
                        "resolver",
                        ConfigOption::Resolver,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "testRunner" => extract_string_valued(
                        &p.value,
                        "testRunner",
                        ConfigOption::TestRunner,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "runner" => extract_string_valued(
                        &p.value,
                        "runner",
                        ConfigOption::Runner,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "snapshotResolver" => extract_string_valued(
                        &p.value,
                        "snapshotResolver",
                        ConfigOption::SnapshotResolver,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "dependencyExtractor" => extract_string_valued(
                        &p.value,
                        "dependencyExtractor",
                        ConfigOption::DependencyExtractor,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "testResultsProcessor" => extract_string_valued(
                        &p.value,
                        "testResultsProcessor",
                        ConfigOption::TestResultsProcessor,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "prettierPath" => extract_string_valued(
                        &p.value,
                        "prettierPath",
                        ConfigOption::PrettierPath,
                        &mut file_refs,
                        &mut skipped,
                    ),

                    // ── testEnvironment (with shorthand mapping) ─────────
                    "testEnvironment" => {
                        if let Some(s) = try_extract_static_string(&p.value) {
                            let specifier = map_test_environment(&s);
                            file_refs.push(ConfigFileRef {
                                option: ConfigOption::TestEnvironment,
                                specifier: specifier.to_string(),
                            });
                        } else {
                            skipped.push(SkippedConfigKey {
                                option: "testEnvironment".to_string(),
                                reason: classify_skip_reason(&p.value),
                            });
                        }
                    }

                    // ── array-of-strings keys ────────────────────────────
                    "setupFiles" => extract_string_array_valued(
                        &p.value,
                        "setupFiles",
                        ConfigOption::SetupFiles,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "setupFilesAfterFramework" => extract_string_array_valued(
                        &p.value,
                        "setupFilesAfterFramework",
                        ConfigOption::SetupFilesAfterFramework,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "setupFilesAfterEnv" => extract_string_array_valued(
                        &p.value,
                        "setupFilesAfterEnv",
                        ConfigOption::SetupFilesAfterFramework,
                        &mut file_refs,
                        &mut skipped,
                    ),
                    "rootDir" => {
                        root_dir = try_extract_static_string(&p.value);
                    }
                    "snapshotSerializers" => extract_string_array_valued(
                        &p.value,
                        "snapshotSerializers",
                        ConfigOption::SnapshotSerializers,
                        &mut file_refs,
                        &mut skipped,
                    ),

                    // ── transform ────────────────────────────────────────
                    "transform" => {
                        extract_transform(&p.value, &mut file_refs, &mut skipped);
                    }

                    // ── testMatch ────────────────────────────────────────
                    "testMatch" => {
                        test_match = Some(extract_plain_string_array(&p.value));
                    }

                    // ── testPathIgnorePatterns ───────────────────────────
                    "testPathIgnorePatterns" => {
                        test_path_ignore_patterns = extract_plain_string_array(&p.value);
                    }

                    // Unknown keys are silently ignored.
                    _ => {}
                }
            }
        }
    }

    JestConfig {
        file_refs,
        test_match: test_match.unwrap_or_else(default_test_match),
        test_path_ignore_patterns,
        skipped,
    }
    .with_root_dir(root_dir.as_deref())
}

// ── value extraction helpers ─────────────────────────────────────────────────

/// Try to extract a static string from an expression.
///
/// Handles:
/// - String literals (`"foo"`)
/// - Plain template literals with no interpolations (`` `foo` ``)
/// - `require.resolve("foo")` calls
///
/// Returns `None` for anything dynamic (template literals with expressions,
/// computed values, etc.).
fn try_extract_static_string(expr: &Expression<'_>) -> Option<String> {
    match expr {
        Expression::StringLiteral(lit) => Some(lit.value.to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() && t.quasis.len() == 1 => {
            Some(t.quasis[0].value.raw.to_string())
        }
        Expression::CallExpression(call) => {
            if is_require_resolve(&call.callee) {
                if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                    return Some(lit.value.to_string());
                }
            }
            None
        }
        _ => None,
    }
}

/// Check whether an expression is `require.resolve`.
///
/// Matches `require.resolve` as a static member expression where the
/// object is `require` and the property is `resolve`.
fn is_require_resolve(expr: &Expression<'_>) -> bool {
    if let Expression::StaticMemberExpression(member) = expr {
        if member.property.name.as_str() == "resolve" {
            if let Expression::Identifier(id) = &member.object {
                return id.name.as_str() == "require";
            }
        }
    }
    false
}

/// Extract a single-string-valued config key (e.g. `preset`, `resolver`).
///
/// If the value is a static string or `require.resolve("...")`, pushes a
/// `ConfigFileRef`. Otherwise records a `SkippedConfigKey`.
fn extract_string_valued(
    expr: &Expression<'_>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    if let Some(s) = try_extract_static_string(expr) {
        out.push(ConfigFileRef {
            option,
            specifier: s,
        });
    } else {
        skipped.push(SkippedConfigKey {
            option: key.to_string(),
            reason: classify_skip_reason(expr),
        });
    }
}

/// Extract an array-of-strings config key (e.g. `setupFiles`).
///
/// For each element that is a static string or `require.resolve("...")`,
/// pushes a `ConfigFileRef`. Non-static elements produce a skip.
fn extract_string_array_valued(
    expr: &Expression<'_>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    if let Expression::ArrayExpression(arr) = expr {
        for elem in &arr.elements {
            match elem {
                ArrayExpressionElement::SpreadElement(_) => {
                    skipped.push(SkippedConfigKey {
                        option: key.to_string(),
                        reason: SkipReason::SpreadElement,
                    });
                }
                _ => {
                    if let Some(e) = elem.as_expression() {
                        if let Some(s) = try_extract_static_string(e) {
                            out.push(ConfigFileRef {
                                option: option.clone(),
                                specifier: s,
                            });
                        } else {
                            skipped.push(SkippedConfigKey {
                                option: key.to_string(),
                                reason: SkipReason::NonStaticArray,
                            });
                        }
                    }
                }
            }
        }
    } else {
        skipped.push(SkippedConfigKey {
            option: key.to_string(),
            reason: classify_skip_reason(expr),
        });
    }
}

/// Extract transformer module specifiers from a `transform` object value.
///
/// Each property value in the transform object is either:
/// - A string: the module specifier directly.
/// - An array: `[module_specifier, options]` — only the first element is used.
/// - `require.resolve("...")` — unwrapped to the string argument.
///
/// Non-conforming values are recorded as skipped with appropriate reasons.
fn extract_transform(
    expr: &Expression<'_>,
    out: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    let obj = match expr {
        Expression::ObjectExpression(obj) => obj,
        _ => return,
    };

    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(_) => {
                skipped.push(SkippedConfigKey {
                    option: "transform".to_string(),
                    reason: SkipReason::SpreadElement,
                });
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                // The value is either a string, require.resolve, or [module, opts]
                if let Some(s) = try_extract_static_string(&p.value) {
                    out.push(ConfigFileRef {
                        option: ConfigOption::Transform,
                        specifier: s,
                    });
                } else if let Expression::ArrayExpression(arr) = &p.value {
                    // [module, opts] tuple — extract first element
                    match arr.elements.first() {
                        Some(elem) => {
                            if let Some(e) = elem.as_expression() {
                                if let Some(s) = try_extract_static_string(e) {
                                    out.push(ConfigFileRef {
                                        option: ConfigOption::Transform,
                                        specifier: s,
                                    });
                                } else {
                                    skipped.push(SkippedConfigKey {
                                        option: "transform".to_string(),
                                        reason: SkipReason::ComputedValue,
                                    });
                                }
                            } else {
                                skipped.push(SkippedConfigKey {
                                    option: "transform".to_string(),
                                    reason: SkipReason::ComputedValue,
                                });
                            }
                        }
                        None => {
                            skipped.push(SkippedConfigKey {
                                option: "transform".to_string(),
                                reason: SkipReason::ComputedValue,
                            });
                        }
                    }
                } else {
                    skipped.push(SkippedConfigKey {
                        option: "transform".to_string(),
                        reason: classify_skip_reason(&p.value),
                    });
                }
            }
        }
    }
}

/// Extract a plain array of strings from an expression (for `testMatch`, etc.).
///
/// Returns an empty vec if the expression is not an array. Non-string elements
/// within the array are silently skipped.
fn extract_plain_string_array(expr: &Expression<'_>) -> Vec<String> {
    if let Expression::ArrayExpression(arr) = expr {
        arr.elements
            .iter()
            .filter_map(|elem| {
                elem.as_expression()
                    .and_then(|e| try_extract_static_string(e))
            })
            .collect()
    } else {
        vec![]
    }
}

/// Classify the skip reason for a non-static expression.
///
/// Examines the expression variant to produce the most specific
/// [`SkipReason`] possible. All template literals — with or without
/// interpolations — are classified as `TemplateLiteral`, since plain
/// template literals are handled by `try_extract_static_string` before
/// this function is reached.
fn classify_skip_reason(expr: &Expression<'_>) -> SkipReason {
    match expr {
        Expression::TemplateLiteral(_) => SkipReason::TemplateLiteral,
        _ => SkipReason::ComputedValue,
    }
}

/// Map Jest's built-in `testEnvironment` shorthands to their full package names.
///
/// Jest interprets `"node"` as `jest-environment-node` and `"jsdom"` as
/// `jest-environment-jsdom`. Any other value is returned unchanged.
fn map_test_environment(s: &str) -> &str {
    match s {
        "node" => "jest-environment-node",
        "jsdom" => "jest-environment-jsdom",
        other => other,
    }
}

/// Return Jest's default `testMatch` globs as owned strings.
fn default_test_match() -> Vec<String> {
    DEFAULT_TEST_MATCH.iter().map(|s| s.to_string()).collect()
}

/// Return an empty `JestConfig` with default `testMatch` globs.
fn empty_config() -> JestConfig {
    JestConfig {
        file_refs: vec![],
        test_match: default_test_match(),
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    }
}
