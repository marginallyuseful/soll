//! `VitestInSourceCollector` — detects `import.meta.vitest` usage and
//! `@vitest-environment` directives in TypeScript and JavaScript files.
//!
//! Produces two optional annotations:
//!
//! - `"vitest_in_source"` (`bool`) — set to `true` when the file contains any
//!   reference to `import.meta.vitest`. Vitest uses this to locate in-source
//!   tests that are conditionally executed inside the production module.
//!
//! - `"vitest_environment"` (`String`) — the per-file environment override
//!   declared via a leading `@vitest-environment <name>` comment (e.g.
//!   `// @vitest-environment jsdom`). When present, Vitest overrides the
//!   default test environment for this file.
//!
//! Both annotations are consumed by the `VitestConfigReducer` to build the
//! Vitest-aware dependency graph. Annotations are only written when detected;
//! absent annotations mean "no in-source test" and "use default environment".

use oxc_ast::ast::{Expression, Statement};
use oxc_span::GetSpan;
use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Typed annotation key written when `import.meta.vitest` is found in the file.
pub const VITEST_IN_SOURCE: AnnotationKey<bool> =
    AnnotationKey::new("vitest_in_source", TypeTag::Bool);

/// Typed annotation key written when a `@vitest-environment` directive is found.
pub const VITEST_ENVIRONMENT: AnnotationKey<String> =
    AnnotationKey::new("vitest_environment", TypeTag::String);

/// Regex-free pattern string for detecting the `@vitest-environment` directive.
///
/// We scan for this byte prefix within comment text to avoid a regex dependency.
const ENV_DIRECTIVE: &str = "@vitest-environment";

/// Detects in-source Vitest usage and per-file environment overrides.
///
/// This collector runs on every TypeScript and JavaScript file (no file filter).
/// It performs two independent scans:
///
/// 1. **AST walk** — looks for `import.meta.vitest` anywhere in the file's
///    expression tree. In the oxc AST this appears as a `StaticMemberExpression`
///    whose `object` is a `MetaProperty { meta: "import", property: "meta" }`
///    and whose own `property.name` is `"vitest"`.
///
/// 2. **Leading comment scan** — inspects comments that appear before the first
///    statement in the file (the "file docblock" zone). Any comment containing
///    `@vitest-environment <name>` sets the environment annotation.
///
/// The reducer gates on vitest config presence before acting on either annotation.
#[derive(Debug)]
pub struct VitestInSourceCollector;

impl VitestInSourceCollector {
    /// Creates a new `VitestInSourceCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for VitestInSourceCollector {
    /// Returns a new `VitestInSourceCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for VitestInSourceCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "VitestInSource"
    }

    /// Runs on all four TypeScript/JavaScript language variants.
    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    /// Requires the full oxc AST to walk expression trees for `import.meta.vitest`.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// No file filter — runs on every TS/JS file in the project.
    ///
    /// Both in-source detection and environment directives apply to any
    /// TypeScript or JavaScript source file, not just test files.
    fn file_filter(&self) -> Option<&crate::custom::traits::FileFilter> {
        None
    }

    /// Scans for `import.meta.vitest` (AST) and `@vitest-environment` (comments).
    ///
    /// Returns `CollectorOutput::default()` for non-TypeScript AST contexts.
    /// When patterns are found, annotations are set in the output:
    ///
    /// - `"vitest_in_source"` → `true` (only written when detected)
    /// - `"vitest_environment"` → `"<name>"` (only written when detected)
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return CollectorOutput::default();
        };

        let mut output = CollectorOutput::default();

        // --- Pass 1: AST walk for import.meta.vitest ---
        let has_in_source = program
            .body
            .iter()
            .any(|stmt| stmt_contains_import_meta_vitest(stmt));

        if has_in_source {
            output.annotations.set_typed(&VITEST_IN_SOURCE, &true);
        }

        // --- Pass 2: leading comment scan for @vitest-environment ---
        //
        // Determine the byte offset of the first statement so we only scan
        // comments that precede it. If the file is empty, we scan all comments.
        let first_stmt_start = program
            .body
            .first()
            .map(|s| s.span().start)
            .unwrap_or(u32::MAX);

        for comment in &program.comments {
            // Only consider comments that begin before the first statement.
            if comment.span.start >= first_stmt_start {
                break;
            }

            // Extract the comment's textual content from the source.
            let content_span = comment.content_span();
            let start = content_span.start as usize;
            let end = content_span.end as usize;

            // Guard against malformed spans that exceed source length.
            let Some(text) = ctx.source.get(start..end) else {
                continue;
            };

            // Look for the directive anywhere within this comment's text.
            if let Some(env_name) = extract_vitest_environment(text) {
                output
                    .annotations
                    .set_typed(&VITEST_ENVIRONMENT, &env_name.to_owned());
                // Only the first matching directive counts; stop scanning.
                break;
            }
        }

        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Returns `true` when `stmt` or any expression inside it references
/// `import.meta.vitest`.
fn stmt_contains_import_meta_vitest(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::ExpressionStatement(s) => expr_contains_import_meta_vitest(&s.expression),
        Statement::BlockStatement(b) => b.body.iter().any(stmt_contains_import_meta_vitest),
        Statement::ReturnStatement(r) => r
            .argument
            .as_ref()
            .is_some_and(expr_contains_import_meta_vitest),
        Statement::VariableDeclaration(v) => v.declarations.iter().any(|d| {
            d.init
                .as_ref()
                .is_some_and(expr_contains_import_meta_vitest)
        }),
        Statement::FunctionDeclaration(f) => f
            .body
            .as_ref()
            .is_some_and(|body| body.statements.iter().any(stmt_contains_import_meta_vitest)),
        Statement::IfStatement(i) => {
            expr_contains_import_meta_vitest(&i.test)
                || stmt_contains_import_meta_vitest(&i.consequent)
                || i.alternate
                    .as_ref()
                    .is_some_and(|alt| stmt_contains_import_meta_vitest(alt))
        }
        Statement::ForStatement(f) => stmt_contains_import_meta_vitest(&f.body),
        Statement::ForInStatement(f) => {
            expr_contains_import_meta_vitest(&f.right) || stmt_contains_import_meta_vitest(&f.body)
        }
        Statement::ForOfStatement(f) => {
            expr_contains_import_meta_vitest(&f.right) || stmt_contains_import_meta_vitest(&f.body)
        }
        Statement::WhileStatement(w) => {
            expr_contains_import_meta_vitest(&w.test) || stmt_contains_import_meta_vitest(&w.body)
        }
        Statement::DoWhileStatement(d) => {
            stmt_contains_import_meta_vitest(&d.body) || expr_contains_import_meta_vitest(&d.test)
        }
        Statement::LabeledStatement(l) => stmt_contains_import_meta_vitest(&l.body),
        Statement::TryStatement(t) => {
            t.block.body.iter().any(stmt_contains_import_meta_vitest)
                || t.handler
                    .as_ref()
                    .is_some_and(|h| h.body.body.iter().any(stmt_contains_import_meta_vitest))
                || t.finalizer
                    .as_ref()
                    .is_some_and(|f| f.body.iter().any(stmt_contains_import_meta_vitest))
        }
        _ => false,
    }
}

/// Returns `true` when `expr` is or contains `import.meta.vitest`.
///
/// In the oxc AST, `import.meta.vitest` is represented as:
///
/// ```text
/// StaticMemberExpression {
///     object: MetaProperty { meta: "import", property: "meta" },
///     property: IdentifierName { name: "vitest" },
/// }
/// ```
///
/// This function matches that specific shape and recurses into sub-expressions
/// for compound constructs (calls, conditionals, arrows, etc.).
fn expr_contains_import_meta_vitest(expr: &Expression<'_>) -> bool {
    match expr {
        // The target pattern: `import.meta.vitest`
        Expression::StaticMemberExpression(member) => {
            if member.property.name.as_str() == "vitest" && is_import_meta(&member.object) {
                return true;
            }
            // Recurse in case the match is nested deeper (e.g., function call on it).
            expr_contains_import_meta_vitest(&member.object)
        }
        Expression::CallExpression(call) => {
            expr_contains_import_meta_vitest(&call.callee)
                || call.arguments.iter().any(|arg| {
                    arg.as_expression()
                        .is_some_and(expr_contains_import_meta_vitest)
                })
        }
        Expression::ArrowFunctionExpression(arrow) => arrow
            .body
            .statements
            .iter()
            .any(stmt_contains_import_meta_vitest),
        Expression::FunctionExpression(f) => f
            .body
            .as_ref()
            .is_some_and(|body| body.statements.iter().any(stmt_contains_import_meta_vitest)),
        Expression::AwaitExpression(aw) => expr_contains_import_meta_vitest(&aw.argument),
        Expression::ConditionalExpression(cond) => {
            expr_contains_import_meta_vitest(&cond.test)
                || expr_contains_import_meta_vitest(&cond.consequent)
                || expr_contains_import_meta_vitest(&cond.alternate)
        }
        Expression::AssignmentExpression(assign) => expr_contains_import_meta_vitest(&assign.right),
        Expression::LogicalExpression(logic) => {
            expr_contains_import_meta_vitest(&logic.left)
                || expr_contains_import_meta_vitest(&logic.right)
        }
        Expression::SequenceExpression(seq) => {
            seq.expressions.iter().any(expr_contains_import_meta_vitest)
        }
        Expression::ParenthesizedExpression(paren) => {
            expr_contains_import_meta_vitest(&paren.expression)
        }
        Expression::UnaryExpression(u) => expr_contains_import_meta_vitest(&u.argument),
        Expression::BinaryExpression(b) => {
            expr_contains_import_meta_vitest(&b.left) || expr_contains_import_meta_vitest(&b.right)
        }
        _ => false,
    }
}

/// Returns `true` when `expr` is exactly the `import.meta` meta-property.
///
/// In oxc, `import.meta` is modelled as `MetaProperty { meta: "import",
/// property: "meta" }`. This helper checks both identifier names to avoid
/// matching unrelated meta-properties such as `new.target`.
fn is_import_meta(expr: &Expression<'_>) -> bool {
    matches!(
        expr,
        Expression::MetaProperty(mp)
            if mp.meta.name.as_str() == "import" && mp.property.name.as_str() == "meta"
    )
}

// ---------------------------------------------------------------------------
// Comment parsing helpers
// ---------------------------------------------------------------------------

/// Extracts the environment name from a comment containing `@vitest-environment`.
///
/// Scans `text` for the literal prefix `@vitest-environment` followed by
/// whitespace and a non-whitespace token. Returns the token as a `&str`
/// borrowed from `text`, or `None` when the directive is absent.
///
/// Both line comments and block comments are handled identically — the caller
/// strips delimiters via `content_span` before passing `text`.
fn extract_vitest_environment(text: &str) -> Option<&str> {
    let pos = text.find(ENV_DIRECTIVE)?;
    let after = &text[pos + ENV_DIRECTIVE.len()..];
    // Skip leading whitespace after the directive keyword.
    let trimmed = after.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    // The environment name is the first whitespace-delimited token.
    let name = trimmed.split_whitespace().next()?;
    Some(name)
}
