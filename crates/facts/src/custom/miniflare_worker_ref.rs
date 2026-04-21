//! `MiniflareWorkerRefCollector` — detects `new Miniflare(...)` constructor calls.
//!
//! Walks the oxc AST to find Miniflare constructor invocations in test files
//! and extracts the wrangler config path via two strategies:
//! 1. Scanning string literals for `wrangler build -c <config>` commands.
//! 2. Scanning for `@soll-wrangler-config <path>` comment directives before
//!    the constructor.

use oxc_ast::ast::{Argument, Expression, ObjectPropertyKind, PropertyKey, Statement};
use soll_core::{category::Language, Diagnostic, DiagnosticBag, ErrorCode, Interner};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Annotation key used to store `Vec<MiniflareWorkerRef>` in the output.
const ANN_KEY: &str = "miniflare_worker_refs";

/// A reference from a test file to a Miniflare worker's wrangler config.
///
/// Produced by [`MiniflareWorkerRefCollector`] for each `new Miniflare(...)`
/// call found in a test file. The `wrangler_config_path` is extracted from
/// either a build command string literal or a `@soll-wrangler-config` comment
/// directive. When neither strategy yields a path, the field is `None` and
/// a `MiniflareNoConfig` diagnostic is emitted.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MiniflareWorkerRef {
    /// Path to the wrangler config (relative to the test file).
    /// Extracted from build command `-c` flag or `@soll-wrangler-config` directive.
    pub wrangler_config_path: Option<String>,
    /// Worker name from the `workers[]` array `name` property.
    pub name: Option<String>,
}

/// Detects `new Miniflare(...)` constructor calls and extracts wrangler config paths.
///
/// Scans test files for Miniflare constructor invocations and resolves the
/// associated wrangler config path using two strategies (in priority order):
///
/// 1. **Build command scanning:** finds string literals containing
///    `wrangler build` or `wrangler deploy --dry-run` and extracts the
///    `-c`/`--config` flag value. Defaults to `"wrangler.toml"` when no flag
///    is present.
/// 2. **Comment directive:** looks for `@soll-wrangler-config <path>` in
///    comments directly preceding the `new Miniflare(...)` call.
///
/// Strategy 1 takes priority when both are present. If neither strategy
/// produces a config path and a Miniflare constructor is found, a
/// `MiniflareNoConfig` diagnostic is emitted.
#[derive(Debug)]
pub struct MiniflareWorkerRefCollector {
    /// Restricts this collector to test files only.
    file_filter: FileFilter,
}

impl MiniflareWorkerRefCollector {
    /// Creates a new `MiniflareWorkerRefCollector` with test-file glob filters.
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec![
                "**/*.test.ts".to_owned(),
                "**/*.test.js".to_owned(),
                "**/*.test.mts".to_owned(),
                "**/*.test.mjs".to_owned(),
                "**/*.spec.ts".to_owned(),
                "**/*.spec.js".to_owned(),
                "**/*.spec.mts".to_owned(),
                "**/*.spec.mjs".to_owned(),
                "**/test/**/*.ts".to_owned(),
                "**/test/**/*.js".to_owned(),
                "**/test/**/*.mts".to_owned(),
                "**/test/**/*.mjs".to_owned(),
                "**/tests/**/*.ts".to_owned(),
                "**/tests/**/*.js".to_owned(),
                "**/tests/**/*.mts".to_owned(),
                "**/tests/**/*.mjs".to_owned(),
            ]),
        }
    }
}

impl Default for MiniflareWorkerRefCollector {
    /// Returns a new `MiniflareWorkerRefCollector` with default test-file filters.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for MiniflareWorkerRefCollector {
    fn name(&self) -> &str {
        "MiniflareWorkerRef"
    }

    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::JavaScript,
            Language::TypeScriptReact,
            Language::JavaScriptReact,
        ]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    fn data_file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Walks the AST to find `new Miniflare(...)` calls and extract config paths.
    ///
    /// Returns `CollectorOutput::default()` for non-TypeScript AST contexts.
    /// For TypeScript contexts, performs three passes:
    /// 1. Collect all `new Miniflare(...)` calls (with their spans and worker names).
    /// 2. Scan all string literals for wrangler build/deploy commands (strategy 1).
    /// 3. Scan comments for `@soll-wrangler-config` directives (strategy 2).
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return CollectorOutput::default();
        };

        // --- Pass 1: find all `new Miniflare(...)` constructor calls ---
        let mut miniflare_calls: Vec<MiniflareCall> = Vec::new();
        for stmt in &program.body {
            collect_miniflare_calls_stmt(stmt, &mut miniflare_calls);
        }

        if miniflare_calls.is_empty() {
            return CollectorOutput::default();
        }

        // --- Pass 2: scan all string literals for wrangler build commands ---
        let mut build_config: Option<String> = None;
        for stmt in &program.body {
            scan_build_commands_stmt(stmt, &mut build_config);
            if build_config.is_some() {
                break;
            }
        }

        // --- Pass 3: scan comments for @soll-wrangler-config directives ---
        // For each Miniflare call, check leading comments.
        let mut directive_config: Option<String> = None;
        for mf_call in &miniflare_calls {
            for comment in &program.comments {
                // Only consider comments that end before the Miniflare call starts.
                if comment.span.end > mf_call.span_start {
                    break;
                }
                let content_span = comment.content_span();
                let start = content_span.start as usize;
                let end = content_span.end as usize;
                if let Some(text) = ctx.source.get(start..end) {
                    if let Some(path) = extract_soll_wrangler_config(text) {
                        directive_config = Some(path.to_owned());
                    }
                }
            }
        }

        // --- Resolve config path: strategy 1 wins over strategy 2 ---
        let config_path = build_config.or(directive_config);

        // --- Build output ---
        let refs: Vec<MiniflareWorkerRef> = miniflare_calls
            .into_iter()
            .map(|call| {
                if config_path.is_none() {
                    diagnostics.push(
                        Diagnostic::new(
                            ErrorCode::MiniflareNoConfig,
                            format!(
                                "Miniflare constructor at offset {} has no wrangler config",
                                call.span_start
                            ),
                        )
                        .with_file(ctx.path.as_str().to_owned()),
                    );
                }
                MiniflareWorkerRef {
                    wrangler_config_path: config_path.clone(),
                    name: call.worker_name,
                }
            })
            .collect();

        let mut output = CollectorOutput::default();
        output.annotations.set(ANN_KEY, &refs);
        output
    }
}

// ---------------------------------------------------------------------------
// Internal types
// ---------------------------------------------------------------------------

/// A detected `new Miniflare(...)` call with its location and extracted name.
struct MiniflareCall {
    /// Byte offset where the NewExpression starts.
    span_start: u32,
    /// Worker name extracted from the `workers: [{ name: "..." }]` property.
    worker_name: Option<String>,
}

// ---------------------------------------------------------------------------
// AST walking: find `new Miniflare(...)` calls
// ---------------------------------------------------------------------------

/// Recursively walks a statement to find `new Miniflare(...)` calls.
fn collect_miniflare_calls_stmt(stmt: &Statement<'_>, out: &mut Vec<MiniflareCall>) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_miniflare_calls_expr(&s.expression, out);
        }
        Statement::VariableDeclaration(v) => {
            for decl in &v.declarations {
                if let Some(init) = &decl.init {
                    collect_miniflare_calls_expr(init, out);
                }
            }
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_miniflare_calls_stmt(s, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_miniflare_calls_expr(e, out);
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_miniflare_calls_stmt(s, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_miniflare_calls_expr(&i.test, out);
            collect_miniflare_calls_stmt(&i.consequent, out);
            if let Some(alt) = &i.alternate {
                collect_miniflare_calls_stmt(alt, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_miniflare_calls_stmt(&f.body, out);
        }
        Statement::ForInStatement(f) => {
            collect_miniflare_calls_expr(&f.right, out);
            collect_miniflare_calls_stmt(&f.body, out);
        }
        Statement::ForOfStatement(f) => {
            collect_miniflare_calls_expr(&f.right, out);
            collect_miniflare_calls_stmt(&f.body, out);
        }
        Statement::WhileStatement(w) => {
            collect_miniflare_calls_expr(&w.test, out);
            collect_miniflare_calls_stmt(&w.body, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_miniflare_calls_stmt(&d.body, out);
            collect_miniflare_calls_expr(&d.test, out);
        }
        Statement::LabeledStatement(l) => {
            collect_miniflare_calls_stmt(&l.body, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_miniflare_calls_stmt(s, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_miniflare_calls_stmt(s, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_miniflare_calls_stmt(s, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an expression to find `new Miniflare(...)` calls.
fn collect_miniflare_calls_expr(expr: &Expression<'_>, out: &mut Vec<MiniflareCall>) {
    match expr {
        Expression::NewExpression(new_expr) => {
            let is_miniflare = matches!(
                &new_expr.callee,
                Expression::Identifier(id) if id.name.as_str() == "Miniflare"
            );
            if is_miniflare {
                let worker_name = extract_worker_name_from_args(&new_expr.arguments);
                out.push(MiniflareCall {
                    span_start: new_expr.span.start,
                    worker_name,
                });
            }
            // Still recurse into arguments to find nested Miniflare calls.
            for arg in &new_expr.arguments {
                if let Some(e) = arg.as_expression() {
                    collect_miniflare_calls_expr(e, out);
                }
            }
        }
        Expression::CallExpression(call) => {
            collect_miniflare_calls_expr(&call.callee, out);
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    collect_miniflare_calls_expr(e, out);
                }
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_miniflare_calls_stmt(s, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_miniflare_calls_stmt(s, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_miniflare_calls_expr(&aw.argument, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_miniflare_calls_expr(&cond.test, out);
            collect_miniflare_calls_expr(&cond.consequent, out);
            collect_miniflare_calls_expr(&cond.alternate, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_miniflare_calls_expr(&assign.right, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_miniflare_calls_expr(&logic.left, out);
            collect_miniflare_calls_expr(&logic.right, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_miniflare_calls_expr(e, out);
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_miniflare_calls_expr(&paren.expression, out);
        }
        _ => {}
    }
}

/// Extracts the worker name from the first `workers: [{ name: "..." }]` property
/// in the Miniflare constructor's object argument.
fn extract_worker_name_from_args(args: &[Argument<'_>]) -> Option<String> {
    let first_arg = args.first()?.as_expression()?;
    let Expression::ObjectExpression(obj) = first_arg else {
        return None;
    };
    // Look for a `workers` property.
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(prop) = prop else {
            continue;
        };
        let key_name = match &prop.key {
            PropertyKey::StaticIdentifier(id) => id.name.as_str(),
            _ => continue,
        };
        if key_name != "workers" {
            continue;
        }
        // Expect the value to be an array expression.
        let Expression::ArrayExpression(arr) = &prop.value else {
            continue;
        };
        // Look at the first element.
        let first_elem = arr.elements.first()?;
        let elem_expr = first_elem.as_expression()?;
        let Expression::ObjectExpression(worker_obj) = elem_expr else {
            continue;
        };
        // Look for a `name` property in the worker object.
        for worker_prop in &worker_obj.properties {
            let ObjectPropertyKind::ObjectProperty(wp) = worker_prop else {
                continue;
            };
            let wp_key = match &wp.key {
                PropertyKey::StaticIdentifier(id) => id.name.as_str(),
                _ => continue,
            };
            if wp_key == "name" {
                if let Expression::StringLiteral(lit) = &wp.value {
                    return Some(lit.value.to_string());
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// AST walking: scan string literals for build commands (Strategy 1)
// ---------------------------------------------------------------------------

/// Recursively walks a statement to find string literals containing build commands.
fn scan_build_commands_stmt(stmt: &Statement<'_>, out: &mut Option<String>) {
    if out.is_some() {
        return;
    }
    match stmt {
        Statement::ExpressionStatement(s) => {
            scan_build_commands_expr(&s.expression, out);
        }
        Statement::VariableDeclaration(v) => {
            for decl in &v.declarations {
                if let Some(init) = &decl.init {
                    scan_build_commands_expr(init, out);
                }
                if out.is_some() {
                    return;
                }
            }
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                scan_build_commands_stmt(s, out);
                if out.is_some() {
                    return;
                }
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                scan_build_commands_expr(e, out);
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    scan_build_commands_stmt(s, out);
                    if out.is_some() {
                        return;
                    }
                }
            }
        }
        Statement::IfStatement(i) => {
            scan_build_commands_expr(&i.test, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_stmt(&i.consequent, out);
            if out.is_some() {
                return;
            }
            if let Some(alt) = &i.alternate {
                scan_build_commands_stmt(alt, out);
            }
        }
        Statement::ForStatement(f) => {
            scan_build_commands_stmt(&f.body, out);
        }
        Statement::ForInStatement(f) => {
            scan_build_commands_expr(&f.right, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_stmt(&f.body, out);
        }
        Statement::ForOfStatement(f) => {
            scan_build_commands_expr(&f.right, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_stmt(&f.body, out);
        }
        Statement::WhileStatement(w) => {
            scan_build_commands_expr(&w.test, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_stmt(&w.body, out);
        }
        Statement::DoWhileStatement(d) => {
            scan_build_commands_stmt(&d.body, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_expr(&d.test, out);
        }
        Statement::LabeledStatement(l) => {
            scan_build_commands_stmt(&l.body, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                scan_build_commands_stmt(s, out);
                if out.is_some() {
                    return;
                }
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    scan_build_commands_stmt(s, out);
                    if out.is_some() {
                        return;
                    }
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    scan_build_commands_stmt(s, out);
                    if out.is_some() {
                        return;
                    }
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an expression to find string literals containing build commands.
fn scan_build_commands_expr(expr: &Expression<'_>, out: &mut Option<String>) {
    if out.is_some() {
        return;
    }
    match expr {
        Expression::StringLiteral(lit) => {
            if let Some(config) = extract_wrangler_config_from_command(lit.value.as_str()) {
                *out = Some(config);
            }
        }
        Expression::CallExpression(call) => {
            scan_build_commands_expr(&call.callee, out);
            for arg in &call.arguments {
                if out.is_some() {
                    return;
                }
                if let Some(e) = arg.as_expression() {
                    scan_build_commands_expr(e, out);
                }
            }
        }
        Expression::NewExpression(new_expr) => {
            scan_build_commands_expr(&new_expr.callee, out);
            for arg in &new_expr.arguments {
                if out.is_some() {
                    return;
                }
                if let Some(e) = arg.as_expression() {
                    scan_build_commands_expr(e, out);
                }
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                scan_build_commands_stmt(s, out);
                if out.is_some() {
                    return;
                }
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    scan_build_commands_stmt(s, out);
                    if out.is_some() {
                        return;
                    }
                }
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                if out.is_some() {
                    return;
                }
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    scan_build_commands_expr(&p.value, out);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if out.is_some() {
                    return;
                }
                if let Some(e) = elem.as_expression() {
                    scan_build_commands_expr(e, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            scan_build_commands_expr(&aw.argument, out);
        }
        Expression::ConditionalExpression(cond) => {
            scan_build_commands_expr(&cond.test, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_expr(&cond.consequent, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_expr(&cond.alternate, out);
        }
        Expression::AssignmentExpression(assign) => {
            scan_build_commands_expr(&assign.right, out);
        }
        Expression::LogicalExpression(logic) => {
            scan_build_commands_expr(&logic.left, out);
            if out.is_some() {
                return;
            }
            scan_build_commands_expr(&logic.right, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                scan_build_commands_expr(e, out);
                if out.is_some() {
                    return;
                }
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            scan_build_commands_expr(&paren.expression, out);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// String parsing helpers
// ---------------------------------------------------------------------------

/// Extracts the wrangler config path from a build/deploy command string.
///
/// Matches commands containing `wrangler build` or `wrangler deploy --dry-run`.
/// Extracts the value after `-c` or `--config` if present, otherwise defaults
/// to `"wrangler.toml"`.
///
/// Returns `None` if the string does not contain a matching command.
fn extract_wrangler_config_from_command(s: &str) -> Option<String> {
    // Check if the string contains a wrangler build or deploy command.
    let is_build = s.contains("wrangler build");
    let is_deploy = s.contains("wrangler deploy") && s.contains("--dry-run");

    if !is_build && !is_deploy {
        return None;
    }

    // Split by whitespace and look for -c or --config flag.
    let parts: Vec<&str> = s.split_whitespace().collect();
    for (i, part) in parts.iter().enumerate() {
        if (*part == "-c" || *part == "--config") && i + 1 < parts.len() {
            return Some(parts[i + 1].to_owned());
        }
    }

    // No config flag → default to wrangler.toml
    Some("wrangler.toml".to_owned())
}

/// Extracts the path from a `@soll-wrangler-config <path>` directive in comment text.
///
/// Returns `None` if the directive is not found. The path is trimmed of
/// surrounding whitespace.
fn extract_soll_wrangler_config(text: &str) -> Option<&str> {
    const TAG: &str = "@soll-wrangler-config";
    let idx = text.find(TAG)?;
    let rest = &text[idx + TAG.len()..];
    let path = rest.trim();
    if path.is_empty() {
        return None;
    }
    Some(path)
}
