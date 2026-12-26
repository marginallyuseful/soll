//! JS/TS Vitest config parser (`vitest.config.js`, `vitest.config.ts`, etc.).
//!
//! This module walks an oxc AST `Program` to extract Vitest configuration from
//! `export default defineConfig(...)`, `export default { ... }`, or
//! `module.exports = { ... }` object literals. It supports string literals,
//! `require.resolve()` calls, arrays, alias objects, and nested sub-objects
//! (`coverage`, `typecheck`, `benchmark`, `browser`).
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Dynamic values (computed expressions, template literals, spread elements)
//! are recorded as [`SkippedConfigKey`] entries rather than silently dropped.
//!
//! # Vitest-specific differences from Jest parsing
//!
//! - **`defineConfig` wrapper:** if the export expression is a call to
//!   `defineConfig`, the first argument is extracted as the config object.
//! - **`test` property nesting:** most test-related options live under a `test`
//!   sub-object in the Vitest config, unlike Jest where they are top-level.
//! - **`resolve.alias`:** supports both object form (`{ "@app": "./src" }`) and
//!   array form (`[{ find: "@app", replacement: "./src" }]`).
//! - **Environment mapping:** `"node"` produces no edge (built-in), `"jsdom"` and
//!   `"happy-dom"` map to their package names, `"edge-runtime"` maps to
//!   `@edge-runtime/vm`, anything else becomes `vitest-environment-{name}`.

use oxc_ast::ast::{Argument, ArrayExpressionElement, Expression, ObjectPropertyKind, Statement};

use crate::types::{
    AliasEntry, ConfigFileRef, ConfigOption, SkipReason, SkippedConfigKey, VitestConfig,
    VitestWorkspace, DEFAULT_EXCLUDE, DEFAULT_INCLUDE, OPEN_INCLUDE,
};

/// Extract Vitest configuration metadata from a parsed JS/TS AST.
///
/// Walks the `program.body` statements looking for config export patterns:
///
/// 1. `module.exports = { ... }` — CJS direct object
/// 2. `module.exports = { ... } satisfies Config` — CJS with TS satisfies
/// 3. `export default { ... }` — ESM direct object
/// 4. `export default { ... } satisfies Config` — ESM with TS satisfies
/// 5. `const config = { ... }; export default config;` — ESM via variable
/// 6. `const config = { ... }; module.exports = config;` — CJS via variable
/// 7. `export default defineConfig({ ... })` — ESM with defineConfig wrapper
/// 8. `module.exports = defineConfig({ ... })` — CJS with defineConfig wrapper
///
/// Returns `None` when no recognisable config export pattern is found in the
/// AST. This prevents non-config files from producing spurious `VitestConfig`
/// annotations when the collector runs on all TypeScript files.
pub fn parse_js<'a>(program: &'a oxc_ast::ast::Program<'a>) -> Option<VitestConfig> {
    let consts = collect_consts(program);
    let Some(config_expr) = find_config_expression(program) else {
        return unreadable_default_refs(program, &consts).map(open_config);
    };

    Some(config_project(config_expr, &consts).map_or_else(empty_config, |project| project.config))
}

pub fn parse_imported_module(source: &str, file_name: &str, export: &str) -> Option<VitestConfig> {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::from_path(file_name).ok()?;
    let parsed = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    if parsed.panicked {
        return None;
    }
    let program = parsed.program;
    let consts = collect_consts(&program);
    let expr = if export == "default" {
        match find_config_expression(&program) {
            Some(expr) => expr,
            None => return unreadable_default_refs(&program, &consts).map(open_config),
        }
    } else {
        find_named_export(&program, export)?
    };
    Some(config_project(expr, &consts).map_or_else(empty_config, |project| project.config))
}

fn find_named_export<'a, 'b>(
    program: &'b oxc_ast::ast::Program<'a>,
    export: &str,
) -> Option<&'b Expression<'a>> {
    let local = program
        .body
        .iter()
        .find_map(|stmt| match stmt {
            Statement::ExportNamedDeclaration(declaration) if declaration.source.is_none() => {
                declaration
                    .specifiers
                    .iter()
                    .find(|specifier| specifier.exported.name() == export)
                    .map(|specifier| specifier.local.name().to_string())
            }
            _ => None,
        })
        .unwrap_or_else(|| export.to_owned());
    program.body.iter().find_map(|stmt| {
        let declaration = match stmt {
            Statement::VariableDeclaration(declaration) => Some(&**declaration),
            Statement::ExportNamedDeclaration(export) => match &export.declaration {
                Some(oxc_ast::ast::Declaration::VariableDeclaration(declaration)) => {
                    Some(&**declaration)
                }
                _ => None,
            },
            _ => None,
        }?;
        declaration.declarations.iter().find_map(|declarator| {
            let binding = declarator.id.get_binding_identifier()?;
            if binding.name.as_str() == local {
                declarator.init.as_ref()
            } else {
                None
            }
        })
    })
}

fn unreadable_default_refs(
    program: &oxc_ast::ast::Program<'_>,
    consts: &Consts,
) -> Option<Vec<ConfigFileRef>> {
    if let Some(raw) = find_raw_config_expression(program) {
        return Some(imported_ref(raw, consts).into_iter().collect());
    }
    program.body.iter().find_map(|stmt| {
        let Statement::ExportNamedDeclaration(export) = stmt else {
            return None;
        };
        let specifier = export
            .specifiers
            .iter()
            .find(|specifier| specifier.exported.name() == "default")?;
        let local = specifier.local.name().to_string();
        let file_ref = match &export.source {
            Some(source) => Some(config_file_ref(source.value.to_string(), local)),
            None => consts
                .imports
                .get(&local)
                .map(|(module, export)| config_file_ref(module.clone(), export.clone())),
        };
        Some(file_ref.into_iter().collect())
    })
}

fn config_file_ref(specifier: String, export: String) -> ConfigFileRef {
    ConfigFileRef {
        option: ConfigOption::ImportedConfig { export },
        specifier,
    }
}

fn imported_ref(expr: &Expression<'_>, consts: &Consts) -> Option<ConfigFileRef> {
    let Expression::Identifier(id) = peel_type_wrappers(expr) else {
        return None;
    };
    let (module, export) = consts.imports.get(id.name.as_str())?;
    Some(config_file_ref(module.clone(), export.clone()))
}

fn imported_part(file_ref: ConfigFileRef) -> ExtractedProject {
    let mut part = unknown_part();
    part.config.file_refs.push(file_ref);
    part
}

fn open_pattern_note(option: &str) -> SkippedConfigKey {
    SkippedConfigKey {
        option: option.to_string(),
        reason: SkipReason::OpenPattern,
    }
}

fn open_config(file_refs: Vec<ConfigFileRef>) -> VitestConfig {
    let mut config = empty_config();
    append_missing(&mut config.include, &[OPEN_INCLUDE.to_string()]);
    config.skipped.push(open_pattern_note("default"));
    config.file_refs = file_refs;
    config
}

#[derive(Clone, Copy, PartialEq)]
enum Combine {
    Alternatives,
    Merge,
}

fn config_project(expr: &Expression<'_>, consts: &Consts) -> Option<ExtractedProject> {
    let expr = peel_parens(expr);
    let expr = peel_parens(unwrap_define_call(expr, "defineConfig").unwrap_or(expr));
    if let Some(file_ref) = imported_ref(expr, consts) {
        return Some(imported_part(file_ref));
    }
    if let Some(obj) = unwrap_to_object(expr) {
        return Some(extract_project(obj, consts));
    }
    let (parts, mode, may_return_nothing) = match expr {
        Expression::ArrowFunctionExpression(arrow) => {
            let mut results = Vec::new();
            let mut may_return_nothing = false;
            if arrow.expression {
                if let Some(Statement::ExpressionStatement(stmt)) = arrow.body.statements.first() {
                    results.push(Some(&stmt.expression));
                }
            } else {
                collect_returns(&arrow.body.statements, &mut results);
                may_return_nothing = !results.is_empty() && falls_through(&arrow.body.statements);
            }
            (results, Combine::Alternatives, may_return_nothing)
        }
        Expression::FunctionExpression(function) => {
            let mut results = Vec::new();
            let mut may_return_nothing = false;
            if let Some(body) = &function.body {
                collect_returns(&body.statements, &mut results);
                may_return_nothing = !results.is_empty() && falls_through(&body.statements);
            }
            (results, Combine::Alternatives, may_return_nothing)
        }
        Expression::CallExpression(call) if is_merge_config(&call.callee) => (
            call.arguments
                .iter()
                .map(|arg| arg.as_expression())
                .collect(),
            Combine::Merge,
            false,
        ),
        _ => return None,
    };
    let mut project = combine(
        parts
            .into_iter()
            .map(|part| {
                part.and_then(|expr| config_project(expr, consts))
                    .unwrap_or_else(unknown_part)
            })
            .chain(may_return_nothing.then(nothing_returned_part)),
        mode,
    )?;
    append_missing(&mut project.config.include, &default_include());
    project.config.exclude = default_exclude();
    clear_aliases(&mut project.config);
    if !project.config.projects.is_empty() {
        let mut own = empty_config();
        own.include = project.config.include.clone();
        project.config.projects.insert(0, own);
    }
    Some(project)
}

fn clear_aliases(config: &mut VitestConfig) {
    config.resolve_aliases.clear();
    config.test_aliases.clear();
    for project in &mut config.projects {
        clear_aliases(project);
    }
}

fn is_merge_config(callee: &Expression<'_>) -> bool {
    matches!(callee, Expression::Identifier(id) if id.name.as_str() == "mergeConfig")
}

fn collect_returns<'a, 'b>(
    statements: &'b [Statement<'a>],
    out: &mut Vec<Option<&'b Expression<'a>>>,
) {
    for statement in statements {
        match statement {
            Statement::ReturnStatement(ret) => out.push(ret.argument.as_ref()),
            Statement::BlockStatement(block) => collect_returns(&block.body, out),
            Statement::IfStatement(branch) => {
                collect_returns(std::slice::from_ref(&branch.consequent), out);
                if let Some(alternate) = &branch.alternate {
                    collect_returns(std::slice::from_ref(alternate), out);
                }
            }
            Statement::SwitchStatement(switch) => {
                for case in &switch.cases {
                    collect_returns(&case.consequent, out);
                }
            }
            Statement::TryStatement(attempt) => {
                collect_returns(&attempt.block.body, out);
                if let Some(handler) = &attempt.handler {
                    collect_returns(&handler.body.body, out);
                }
                if let Some(finalizer) = &attempt.finalizer {
                    collect_returns(&finalizer.body, out);
                }
            }
            Statement::LabeledStatement(labeled) => {
                collect_returns(std::slice::from_ref(&labeled.body), out);
            }
            Statement::ForStatement(looping) => {
                collect_returns(std::slice::from_ref(&looping.body), out);
            }
            Statement::ForInStatement(looping) => {
                collect_returns(std::slice::from_ref(&looping.body), out);
            }
            Statement::ForOfStatement(looping) => {
                collect_returns(std::slice::from_ref(&looping.body), out);
            }
            Statement::WhileStatement(looping) => {
                collect_returns(std::slice::from_ref(&looping.body), out);
            }
            Statement::DoWhileStatement(looping) => {
                collect_returns(std::slice::from_ref(&looping.body), out);
            }
            _ => {}
        }
    }
}

fn falls_through(statements: &[Statement<'_>]) -> bool {
    !statements.iter().any(ends_the_function)
}

fn ends_the_function(statement: &Statement<'_>) -> bool {
    match statement {
        Statement::ReturnStatement(_) | Statement::ThrowStatement(_) => true,
        Statement::BlockStatement(block) => block.body.iter().any(ends_the_function),
        Statement::IfStatement(branch) => {
            ends_the_function(&branch.consequent)
                && branch.alternate.as_ref().is_some_and(ends_the_function)
        }
        Statement::TryStatement(attempt) => {
            attempt
                .finalizer
                .as_ref()
                .is_some_and(|finalizer| finalizer.body.iter().any(ends_the_function))
                || (attempt.block.body.iter().any(ends_the_function)
                    && attempt
                        .handler
                        .as_ref()
                        .is_none_or(|handler| handler.body.body.iter().any(ends_the_function)))
        }
        Statement::LabeledStatement(labeled) => ends_the_function(&labeled.body),
        Statement::SwitchStatement(switch) => {
            switch.cases.iter().any(|case| case.test.is_none())
                && switch
                    .cases
                    .last()
                    .is_some_and(|case| !case.consequent.is_empty())
                && switch.cases.iter().all(|case| {
                    case.consequent.is_empty() || case.consequent.iter().any(ends_the_function)
                })
        }
        _ => false,
    }
}

fn nothing_returned_part() -> ExtractedProject {
    ExtractedProject {
        config: empty_config(),
        own_include: false,
        own_exclude: false,
        inherits_parent: false,
        base_dir: BaseDir::Unset,
    }
}

fn unknown_part() -> ExtractedProject {
    ExtractedProject {
        config: empty_config(),
        own_include: true,
        own_exclude: false,
        inherits_parent: false,
        base_dir: BaseDir::Unset,
    }
}

fn combine(
    parts: impl Iterator<Item = ExtractedProject>,
    mode: Combine,
) -> Option<ExtractedProject> {
    parts.reduce(|a, b| join(a, b, mode))
}

fn join(a: ExtractedProject, b: ExtractedProject, mode: Combine) -> ExtractedProject {
    let (mut config, other) = (a.config, b.config);
    if mode == Combine::Alternatives || (a.own_include && b.own_include) {
        append_missing(&mut config.include, &other.include);
    } else if b.own_include {
        config.include = other.include;
    }
    for (target, extra) in [
        (&mut config.include_source, &other.include_source),
        (&mut config.benchmark_include, &other.benchmark_include),
        (&mut config.typecheck_include, &other.typecheck_include),
    ] {
        append_missing(target, extra);
    }
    for (target, extra) in [
        (&mut config.benchmark_exclude, &other.benchmark_exclude),
        (&mut config.typecheck_exclude, &other.typecheck_exclude),
    ] {
        if mode == Combine::Alternatives {
            target.retain(|pattern| extra.contains(pattern));
        } else {
            append_missing(target, extra);
        }
    }
    append_unique(&mut config.file_refs, other.file_refs);
    append_unique(&mut config.resolve_aliases, other.resolve_aliases);
    append_unique(&mut config.test_aliases, other.test_aliases);
    append_unique(&mut config.skipped, other.skipped);
    config.projects.extend(other.projects);
    ExtractedProject {
        config,
        own_include: a.own_include || b.own_include,
        own_exclude: a.own_exclude || b.own_exclude,
        inherits_parent: a.inherits_parent || b.inherits_parent,
        base_dir: BaseDir::Unset,
    }
}

fn append_unique<T: PartialEq>(target: &mut Vec<T>, extra: Vec<T>) {
    for item in extra {
        if !target.contains(&item) {
            target.push(item);
        }
    }
}

fn peel_parens<'a, 'b>(expr: &'b Expression<'a>) -> &'b Expression<'a> {
    match expr {
        Expression::ParenthesizedExpression(paren) => peel_parens(&paren.expression),
        _ => expr,
    }
}

/// Extract Vitest workspace configuration metadata from a parsed JS/TS AST.
///
/// Walks the `program.body` statements looking for workspace export patterns:
///
/// 1. `export default defineWorkspace([...])` — ESM with defineWorkspace wrapper
/// 2. `export default [...]` — ESM direct array
/// 3. `module.exports = defineWorkspace([...])` — CJS with defineWorkspace wrapper
/// 4. `module.exports = [...]` — CJS direct array
/// 5. Variable binding: `const ws = [...]; export default ws;`
///
/// Workspace files export an array whose elements are either string globs
/// (project directory patterns) or inline config objects. String literals become
/// [`VitestWorkspace::project_globs`], object expressions are parsed into
/// [`VitestWorkspace::inline_projects`] via [`extract_from_object`], and anything
/// else is recorded in [`VitestWorkspace::skipped`].
///
/// Returns `None` when no recognisable workspace export pattern is found in the
/// AST. This prevents non-workspace files from producing spurious `VitestWorkspace`
/// annotations.
pub fn parse_workspace_js(program: &oxc_ast::ast::Program<'_>) -> Option<VitestWorkspace> {
    let config_expr = find_config_expression(program)?;

    // Unwrap defineWorkspace() call if present.
    let unwrapped = unwrap_define_call(config_expr, "defineWorkspace").unwrap_or(config_expr);

    let arr = match unwrap_to_array(unwrapped) {
        Some(arr) => arr,
        None => {
            return Some(VitestWorkspace {
                project_globs: vec![],
                inline_projects: vec![],
                skipped: vec![],
            })
        }
    };

    Some(extract_workspace_from_array(arr, &collect_consts(program)))
}

/// Unwrap an expression to its inner `ArrayExpression`.
///
/// Handles direct `ArrayExpression`, `TSSatisfiesExpression`, and
/// `TSAsExpression` wrappers by recursively peeling type assertion layers.
fn unwrap_to_array<'a, 'b>(
    expr: &'b Expression<'a>,
) -> Option<&'b oxc_ast::ast::ArrayExpression<'a>> {
    match expr {
        Expression::ArrayExpression(arr) => Some(arr),
        Expression::TSSatisfiesExpression(ts) => unwrap_to_array(&ts.expression),
        Expression::TSAsExpression(ts) => unwrap_to_array(&ts.expression),
        _ => None,
    }
}

/// Extract workspace entries from a top-level array expression.
///
/// Iterates the array elements and classifies each one:
/// - **StringLiteral / plain template literal:** added to [`VitestWorkspace::project_globs`].
/// - **ObjectExpression:** parsed as an inline project config via [`extract_from_object`]
///   and added to [`VitestWorkspace::inline_projects`].
/// - **SpreadElement:** recorded in [`VitestWorkspace::skipped`] as [`SkipReason::SpreadElement`].
/// - **Anything else:** recorded in [`VitestWorkspace::skipped`] with the appropriate
///   [`SkipReason`] (template literal vs computed value).
fn extract_workspace_from_array(
    arr: &oxc_ast::ast::ArrayExpression<'_>,
    consts: &Consts,
) -> VitestWorkspace {
    let mut project_globs: Vec<String> = Vec::new();
    let mut inline_projects: Vec<VitestConfig> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();

    for elem in &arr.elements {
        match elem {
            ArrayExpressionElement::SpreadElement(_) => {
                skipped.push(SkippedConfigKey {
                    option: "workspace_entry".to_string(),
                    reason: SkipReason::SpreadElement,
                });
            }
            _ => {
                if let Some(expr) = elem.as_expression() {
                    // Try as a string literal (glob pattern)
                    if let Some(s) = try_extract_static_string(expr) {
                        project_globs.push(s);
                        continue;
                    }
                    // Try as an object expression (inline config)
                    if let Some(obj) = unwrap_to_object(expr) {
                        inline_projects.push(extract_from_object(obj, consts));
                        continue;
                    }
                    // Non-extractable: record skip with appropriate reason
                    skipped.push(SkippedConfigKey {
                        option: "workspace_entry".to_string(),
                        reason: classify_skip_reason(expr),
                    });
                }
            }
        }
    }

    VitestWorkspace {
        project_globs,
        inline_projects,
        skipped,
    }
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
    let Some(expr) = find_raw_config_expression(program) else {
        return find_listed_default(program);
    };

    // If the expression is an identifier, resolve single-hop binding
    if let Expression::Identifier(id) = expr {
        return resolve_identifier(program, id.name.as_str());
    }

    Some(expr)
}

fn find_listed_default<'a, 'b>(
    program: &'b oxc_ast::ast::Program<'a>,
) -> Option<&'b Expression<'a>> {
    program.body.iter().find_map(|stmt| {
        let Statement::ExportNamedDeclaration(export) = stmt else {
            return None;
        };
        if export.source.is_some() {
            return None;
        }
        let specifier = export
            .specifiers
            .iter()
            .find(|specifier| specifier.exported.name() == "default")?;
        resolve_identifier(program, &specifier.local.name())
    })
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
        // Pattern 1/2/6/8: module.exports = <expr>
        if let Statement::ExpressionStatement(expr_stmt) = stmt {
            if let Expression::AssignmentExpression(assign) = &expr_stmt.expression {
                if is_module_exports_lhs(&assign.left) {
                    return Some(&assign.right);
                }
            }
        }

        // Pattern 3/4/5/7: export default <expr>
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

/// Unwrap a `<name>(arg)` call expression to its first argument.
///
/// Used for the type-safe wrappers `defineConfig`, `defineWorkspace` and
/// `defineProject`. Returns `None` when the callee is not the identifier
/// `name` or the call has no arguments.
fn unwrap_define_call<'a, 'b>(expr: &'b Expression<'a>, name: &str) -> Option<&'b Expression<'a>> {
    if let Expression::CallExpression(call) = expr {
        if let Expression::Identifier(id) = &call.callee {
            if id.name.as_str() == name {
                if let Some(arg) = call.arguments.first() {
                    return arg.as_expression();
                }
            }
        }
    }
    None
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

struct ExtractedProject {
    config: VitestConfig,
    own_include: bool,
    own_exclude: bool,
    inherits_parent: bool,
    base_dir: BaseDir,
}

enum BaseDir {
    Unset,
    Static(String),
    Unreadable,
}

impl ExtractedProject {
    fn unreadable() -> Self {
        Self {
            config: empty_config(),
            own_include: false,
            own_exclude: false,
            inherits_parent: false,
            base_dir: BaseDir::Unreadable,
        }
    }

    fn into_config(self, parent_include: &[String], parent_exclude: &[String]) -> VitestConfig {
        let mut config = self.config;
        if self.inherits_parent {
            if !self.own_include {
                config.include = parent_include.to_vec();
            }
            if !self.own_exclude {
                config.exclude = parent_exclude.to_vec();
            }
        }
        match self.base_dir {
            BaseDir::Unset => {}
            BaseDir::Static(base) => {
                if !base.is_empty() && config.include != DEFAULT_INCLUDE {
                    match put_under_directory(&base, &config.include) {
                        Some(moved) => config.include = moved,
                        None => widen_include(&mut config.include, parent_include),
                    }
                }
            }
            BaseDir::Unreadable => widen_include(&mut config.include, parent_include),
        }
        config
    }
}

fn widen_include(include: &mut Vec<String>, parent_include: &[String]) {
    let below_any_directory: Vec<String> = include
        .iter()
        .filter_map(|pattern| below_any_directory(pattern))
        .collect();
    append_missing(include, &below_any_directory);
    append_missing(include, parent_include);
}

fn below_any_directory(pattern: &str) -> Option<String> {
    let mut relative = pattern;
    while let Some(rest) = relative
        .strip_prefix("./")
        .or_else(|| relative.strip_prefix("../"))
    {
        relative = rest;
    }
    if relative.is_empty() || relative.starts_with('/') {
        None
    } else if relative.starts_with("**/") {
        Some(relative.to_owned())
    } else {
        Some(format!("**/{relative}"))
    }
}

fn append_missing(patterns: &mut Vec<String>, extra: &[String]) {
    for pattern in extra {
        if !patterns.contains(pattern) {
            patterns.push(pattern.clone());
        }
    }
}

fn put_under_directory(base: &str, patterns: &[String]) -> Option<Vec<String>> {
    patterns
        .iter()
        .map(|pattern| {
            let relative = pattern.trim_start_matches("./");
            if relative.starts_with('/') || relative.starts_with("../") {
                None
            } else {
                Some(format!("{base}/{relative}"))
            }
        })
        .collect()
}

fn normalize_base_dir(value: &str) -> Option<String> {
    let trimmed = value.trim_start_matches("./").trim_end_matches('/');
    let trimmed = if trimmed == "." { "" } else { trimmed };
    let unreadable = trimmed.starts_with('/')
        || trimmed.split('/').any(|segment| segment == "..")
        || trimmed.contains(['*', '?', '[', ']', '{', '}', '(', ')', '!']);
    (!unreadable).then(|| trimmed.to_owned())
}

fn base_dir_from(values: &[Option<String>]) -> BaseDir {
    match values {
        [] => BaseDir::Unset,
        [Some(value)] => normalize_base_dir(value).map_or(BaseDir::Unreadable, BaseDir::Static),
        _ => BaseDir::Unreadable,
    }
}

fn test_base_dir_values(test_obj: &oxc_ast::ast::ObjectExpression<'_>) -> Vec<Option<String>> {
    test_obj
        .properties
        .iter()
        .filter_map(|prop| match prop {
            ObjectPropertyKind::ObjectProperty(p)
                if matches!(p.key.static_name().as_deref(), Some("root" | "dir")) =>
            {
                Some(try_extract_static_string(&p.value))
            }
            _ => None,
        })
        .collect()
}

fn extract_from_object(obj: &oxc_ast::ast::ObjectExpression<'_>, consts: &Consts) -> VitestConfig {
    extract_project(obj, consts).config
}

/// Extract Vitest config from the top-level config object.
///
/// Iterates over the object's properties looking for the `test` and `resolve`
/// sub-objects. Test-related options are extracted from the `test` property,
/// while `resolve.alias` is extracted from the `resolve` property. Spread
/// elements at the top level are recorded as skipped entries.
fn extract_project(obj: &oxc_ast::ast::ObjectExpression<'_>, consts: &Consts) -> ExtractedProject {
    let mut file_refs: Vec<ConfigFileRef> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();
    let mut include: Option<Vec<String>> = None;
    let mut exclude: Option<Vec<String>> = None;
    let mut projects: Vec<ExtractedProject> = Vec::new();
    let mut include_source: Vec<String> = Vec::new();
    let mut benchmark_include: Vec<String> = Vec::new();
    let mut benchmark_exclude: Vec<String> = Vec::new();
    let mut typecheck_include: Vec<String> = Vec::new();
    let mut typecheck_exclude: Vec<String> = Vec::new();
    let mut resolve_aliases: Vec<AliasEntry> = Vec::new();
    let mut test_aliases: Vec<AliasEntry> = Vec::new();
    let mut inherits_parent = false;
    let mut base_dir_values: Vec<Option<String>> = Vec::new();

    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(_) => {
                skipped.push(SkippedConfigKey {
                    option: "<spread>".to_string(),
                    reason: SkipReason::SpreadElement,
                });
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                let key_name = match p.key.static_name() {
                    Some(name) => name,
                    None => continue,
                };

                match key_name.as_ref() {
                    "extends" => {
                        inherits_parent =
                            !matches!(&p.value, Expression::BooleanLiteral(lit) if !lit.value);
                    }
                    "root" => base_dir_values.push(try_extract_static_string(&p.value)),
                    "test" => {
                        if let Some(test_obj) = unwrap_to_object(&p.value) {
                            base_dir_values.extend(test_base_dir_values(test_obj));
                            extract_test_options(
                                test_obj,
                                consts,
                                &mut file_refs,
                                &mut skipped,
                                &mut include,
                                &mut exclude,
                                &mut projects,
                                &mut include_source,
                                &mut benchmark_include,
                                &mut benchmark_exclude,
                                &mut typecheck_include,
                                &mut typecheck_exclude,
                                &mut test_aliases,
                            );
                        }
                    }
                    "resolve" => {
                        if let Some(resolve_obj) = unwrap_to_object(&p.value) {
                            extract_resolve_options(resolve_obj, &mut resolve_aliases);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let own_include = include.is_some();
    let own_exclude = exclude.is_some();
    let include = include.unwrap_or_else(default_include);
    let exclude = exclude.unwrap_or_else(default_exclude);
    let projects = projects
        .into_iter()
        .map(|project| project.into_config(&include, &exclude))
        .collect();

    ExtractedProject {
        config: VitestConfig {
            file_refs,
            include,
            exclude,
            include_source,
            benchmark_include,
            benchmark_exclude,
            typecheck_include,
            typecheck_exclude,
            resolve_aliases,
            test_aliases,
            projects,
            skipped,
        },
        own_include,
        own_exclude,
        inherits_parent,
        base_dir: base_dir_from(&base_dir_values),
    }
}

/// Extract test-related options from the `test` sub-object of a Vitest config.
///
/// Vitest nests most test configuration under a `test` property, unlike Jest
/// where options are at the top level. This function walks the `test` object
/// and dispatches each known key to the appropriate extractor.
#[allow(clippy::too_many_arguments)]
fn extract_test_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    consts: &Consts,
    file_refs: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
    include: &mut Option<Vec<String>>,
    exclude: &mut Option<Vec<String>>,
    projects: &mut Vec<ExtractedProject>,
    include_source: &mut Vec<String>,
    benchmark_include: &mut Vec<String>,
    benchmark_exclude: &mut Vec<String>,
    typecheck_include: &mut Vec<String>,
    typecheck_exclude: &mut Vec<String>,
    test_aliases: &mut Vec<AliasEntry>,
) {
    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(_) => {
                skipped.push(SkippedConfigKey {
                    option: "<spread>".to_string(),
                    reason: SkipReason::SpreadElement,
                });
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                let key_name = match p.key.static_name() {
                    Some(name) => name,
                    None => continue,
                };

                match key_name.as_ref() {
                    // ── single-string keys ───────────────────────────────
                    "globalSetup" => extract_string_or_array_valued(
                        &p.value,
                        "globalSetup",
                        ConfigOption::GlobalSetup,
                        file_refs,
                        skipped,
                    ),

                    // ── environment (with Vitest-specific mapping) ───────
                    "environment" => {
                        if let Some(s) = try_extract_static_string(&p.value) {
                            if let Some(specifier) = map_environment(&s) {
                                file_refs.push(ConfigFileRef {
                                    option: ConfigOption::Environment,
                                    specifier,
                                });
                            }
                            // "node" -> None, no ref emitted
                        } else {
                            skipped.push(SkippedConfigKey {
                                option: "environment".to_string(),
                                reason: classify_skip_reason(&p.value),
                            });
                        }
                    }

                    // ── array-of-strings keys ────────────────────────────
                    "setupFiles" => extract_string_or_array_valued(
                        &p.value,
                        "setupFiles",
                        ConfigOption::SetupFiles,
                        file_refs,
                        skipped,
                    ),
                    "snapshotSerializers" => extract_string_array_valued(
                        &p.value,
                        "snapshotSerializers",
                        ConfigOption::SnapshotSerializers,
                        file_refs,
                        skipped,
                    ),
                    "reporters" => extract_string_array_valued(
                        &p.value,
                        "reporters",
                        ConfigOption::Reporters,
                        file_refs,
                        skipped,
                    ),

                    // ── glob pattern fields ──────────────────────────────
                    "include" => {
                        *include = Some(extract_include_patterns(&p.value, consts, skipped));
                    }
                    "exclude" => {
                        *exclude = Some(extract_plain_string_array(&p.value));
                    }
                    "projects" => extract_projects(&p.value, consts, projects, skipped),
                    "includeSource" => {
                        *include_source = extract_plain_string_array(&p.value);
                    }

                    // ── nested sub-objects ────────────────────────────────
                    "coverage" => {
                        if let Some(cov_obj) = unwrap_to_object(&p.value) {
                            extract_coverage_options(cov_obj, file_refs, skipped);
                        }
                    }
                    "typecheck" => {
                        if let Some(tc_obj) = unwrap_to_object(&p.value) {
                            extract_typecheck_options(
                                tc_obj,
                                file_refs,
                                skipped,
                                typecheck_include,
                                typecheck_exclude,
                            );
                        }
                    }
                    "benchmark" => {
                        if let Some(bench_obj) = unwrap_to_object(&p.value) {
                            extract_benchmark_options(
                                bench_obj,
                                benchmark_include,
                                benchmark_exclude,
                            );
                        }
                    }
                    "browser" => {
                        if let Some(browser_obj) = unwrap_to_object(&p.value) {
                            extract_browser_options(browser_obj, file_refs, skipped);
                        }
                    }
                    "alias" => {
                        extract_alias_entries(&p.value, test_aliases);
                    }

                    _ => {}
                }
            }
        }
    }
}

fn extract_projects(
    expr: &Expression<'_>,
    consts: &Consts,
    projects: &mut Vec<ExtractedProject>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    let Some(arr) = unwrap_to_array(expr) else {
        skip_project(classify_skip_reason(expr), projects, skipped);
        return;
    };

    for elem in &arr.elements {
        match elem {
            ArrayExpressionElement::SpreadElement(_) => {
                skip_project(SkipReason::SpreadElement, projects, skipped);
            }
            _ => {
                let Some(entry) = elem.as_expression() else {
                    continue;
                };
                let entry = unwrap_define_call(entry, "defineProject").unwrap_or(entry);
                if let Some(obj) = unwrap_to_object(entry) {
                    projects.push(extract_project(obj, consts));
                } else if try_extract_static_string(entry).is_some() {
                    skip_project(SkipReason::ProjectPath, projects, skipped);
                } else {
                    skip_project(classify_skip_reason(entry), projects, skipped);
                }
            }
        }
    }
}

fn skip_project(
    reason: SkipReason,
    projects: &mut Vec<ExtractedProject>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    skipped.push(SkippedConfigKey {
        option: "projects".to_string(),
        reason,
    });
    projects.push(ExtractedProject::unreadable());
}

/// Extract `resolve.alias` from the `resolve` sub-object.
///
/// Vitest inherits Vite's `resolve.alias` configuration. The alias value can
/// be either an object (`{ "@app": "./src" }`) or an array of
/// `{ find, replacement }` entries. Both forms are handled here.
fn extract_resolve_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    resolve_aliases: &mut Vec<AliasEntry>,
) {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            if key_name.as_ref() == "alias" {
                extract_alias_entries(&p.value, resolve_aliases);
            }
        }
    }
}

/// Extract alias entries from either an object or array form.
///
/// Vitest supports two forms for alias configuration:
/// - **Object form:** `{ "@app": "./src", "@utils": "./src/utils" }` — each
///   property key becomes `find` and the string value becomes `replacement`.
/// - **Array form:** `[{ find: "@app", replacement: "./src" }]` — each
///   element is an object with explicit `find` and `replacement` properties.
///
/// Non-extractable entries are silently skipped.
fn extract_alias_entries(expr: &Expression<'_>, aliases: &mut Vec<AliasEntry>) {
    match expr {
        Expression::ObjectExpression(obj) => {
            // Object form: { "@app": "./src" }
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    if let Some(key) = p.key.static_name() {
                        if let Some(val) = try_extract_static_string(&p.value) {
                            aliases.push(AliasEntry {
                                find: key.to_string(),
                                replacement: val,
                            });
                        }
                    }
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            // Array form: [{ find: "@app", replacement: "./src" }]
            for elem in &arr.elements {
                if let Some(elem_expr) = elem.as_expression() {
                    if let Some(entry) = extract_alias_from_object(elem_expr) {
                        aliases.push(entry);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Extract a single `AliasEntry` from an object expression with `find` and
/// `replacement` properties.
///
/// Returns `None` if the object does not have both `find` and `replacement`
/// as static string values. This handles the array-of-objects alias form
/// that Vite/Vitest supports.
fn extract_alias_from_object(expr: &Expression<'_>) -> Option<AliasEntry> {
    let obj = unwrap_to_object(expr)?;
    let mut find: Option<String> = None;
    let mut replacement: Option<String> = None;

    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            match key_name.as_ref() {
                "find" => {
                    find = try_extract_static_string(&p.value);
                }
                "replacement" => {
                    replacement = try_extract_static_string(&p.value);
                }
                _ => {}
            }
        }
    }

    match (find, replacement) {
        (Some(f), Some(r)) => Some(AliasEntry {
            find: f,
            replacement: r,
        }),
        _ => None,
    }
}

/// Extract coverage sub-options from the `test.coverage` object.
///
/// Handles `provider` (single string) and `reporter` (array of strings).
fn extract_coverage_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    file_refs: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            match key_name.as_ref() {
                "provider" => extract_string_valued(
                    &p.value,
                    "coverage.provider",
                    ConfigOption::CoverageProvider,
                    file_refs,
                    skipped,
                ),
                "reporter" => extract_string_array_valued(
                    &p.value,
                    "coverage.reporter",
                    ConfigOption::CoverageReporter,
                    file_refs,
                    skipped,
                ),
                _ => {}
            }
        }
    }
}

/// Extract typecheck sub-options from the `test.typecheck` object.
///
/// Handles `include` (glob array), `exclude` (glob array), and `checker`
/// (single string referencing the type checker binary).
fn extract_typecheck_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    file_refs: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
    typecheck_include: &mut Vec<String>,
    typecheck_exclude: &mut Vec<String>,
) {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            match key_name.as_ref() {
                "include" => {
                    *typecheck_include = extract_plain_string_array(&p.value);
                }
                "exclude" => {
                    *typecheck_exclude = extract_plain_string_array(&p.value);
                }
                "checker" => extract_string_valued(
                    &p.value,
                    "typecheck.checker",
                    ConfigOption::TypecheckChecker,
                    file_refs,
                    skipped,
                ),
                _ => {}
            }
        }
    }
}

/// Extract benchmark sub-options from the `test.benchmark` object.
///
/// Handles `include` (glob array) and `exclude` (glob array).
fn extract_benchmark_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    benchmark_include: &mut Vec<String>,
    benchmark_exclude: &mut Vec<String>,
) {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            match key_name.as_ref() {
                "include" => {
                    *benchmark_include = extract_plain_string_array(&p.value);
                }
                "exclude" => {
                    *benchmark_exclude = extract_plain_string_array(&p.value);
                }
                _ => {}
            }
        }
    }
}

/// Extract browser sub-options from the `test.browser` object.
///
/// Handles `provider` (single string referencing the browser automation provider).
fn extract_browser_options(
    obj: &oxc_ast::ast::ObjectExpression<'_>,
    file_refs: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            let key_name = match p.key.static_name() {
                Some(name) => name,
                None => continue,
            };

            if key_name.as_ref() == "provider" {
                extract_string_valued(
                    &p.value,
                    "browser.provider",
                    ConfigOption::BrowserProvider,
                    file_refs,
                    skipped,
                );
            }
        }
    }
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

/// Extract a single-string-valued config key (e.g. `globalSetup`, `typecheck.checker`).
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

fn extract_string_or_array_valued(
    expr: &Expression<'_>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
) {
    if let Expression::ArrayExpression(_) = expr {
        extract_string_array_valued(expr, key, option, out, skipped);
    } else {
        extract_string_valued(expr, key, option, out, skipped);
    }
}

/// Extract an array-of-strings config key (e.g. `setupFiles`, `reporters`).
///
/// For each element that is a static string or `require.resolve("...")`,
/// pushes a `ConfigFileRef`. Non-static elements produce a skip. Spread
/// elements produce a `SpreadElement` skip.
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

fn extract_include_patterns(
    expr: &Expression<'_>,
    consts: &Consts,
    skipped: &mut Vec<SkippedConfigKey>,
) -> Vec<String> {
    let mut patterns = extract_plain_string_array(expr);
    let is_static = matches!(expr, Expression::ArrayExpression(arr)
        if arr.elements.iter().all(|elem| elem.as_expression().is_some_and(|e| try_extract_static_string(e).is_some())));
    if !is_static {
        let value = pattern_value(expr, consts, 0);
        append_missing(&mut patterns, &value.patterns);
        let named_or_listed = matches!(
            peel_type_wrappers(expr),
            Expression::Identifier(_)
                | Expression::ArrayExpression(_)
                | Expression::ConditionalExpression(_)
        );
        if value.open && named_or_listed {
            append_missing(&mut patterns, &[OPEN_INCLUDE.to_string()]);
            skipped.push(open_pattern_note("include"));
        }
        append_missing(&mut patterns, &default_include());
    }
    patterns
}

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

/// Map Vitest's environment names to their package specifiers.
///
/// Vitest treats some environment names specially:
/// - `"node"` — built into Vitest, no external dependency needed (returns `None`).
/// - `"jsdom"` — maps to `jsdom` package.
/// - `"happy-dom"` — maps to `happy-dom` package.
/// - `"edge-runtime"` — maps to `@edge-runtime/vm` package.
/// - Anything else — maps to `vitest-environment-{name}` convention.
fn map_environment(s: &str) -> Option<String> {
    match s {
        "node" => None,
        "jsdom" => Some("jsdom".to_string()),
        "happy-dom" => Some("happy-dom".to_string()),
        "edge-runtime" => Some("@edge-runtime/vm".to_string()),
        other => Some(format!("vitest-environment-{other}")),
    }
}

const CONST_DEPTH_LIMIT: usize = 16;

#[derive(Clone, Default)]
struct PatternValue {
    patterns: Vec<String>,
    open: bool,
}

#[derive(Default)]
struct Consts {
    values: std::collections::HashMap<String, PatternValue>,
    imports: std::collections::HashMap<String, ConfigOptionRef>,
}

type ConfigOptionRef = (String, String);

fn collect_consts(program: &oxc_ast::ast::Program<'_>) -> Consts {
    let mut consts = Consts::default();
    for stmt in &program.body {
        if let Statement::ImportDeclaration(import) = stmt {
            if import.import_kind.is_type() {
                continue;
            }
            let module = import.source.value.to_string();
            for specifier in import.specifiers.iter().flatten() {
                use oxc_ast::ast::ImportDeclarationSpecifier as Specifier;
                match specifier {
                    Specifier::ImportDefaultSpecifier(default)
                        if !default.local.name.is_empty() =>
                    {
                        consts.imports.insert(
                            default.local.name.to_string(),
                            (module.clone(), "default".to_owned()),
                        );
                    }
                    Specifier::ImportSpecifier(named) if !named.import_kind.is_type() => {
                        consts.imports.insert(
                            named.local.name.to_string(),
                            (module.clone(), named.imported.name().to_string()),
                        );
                    }
                    _ => {}
                }
            }
        }
        let declaration = match stmt {
            Statement::VariableDeclaration(decl) => Some(&**decl),
            Statement::ExportNamedDeclaration(export) => match &export.declaration {
                Some(oxc_ast::ast::Declaration::VariableDeclaration(decl)) => Some(&**decl),
                _ => None,
            },
            _ => None,
        };
        let Some(decl) = declaration else {
            continue;
        };
        if decl.kind != oxc_ast::ast::VariableDeclarationKind::Const {
            continue;
        }
        for declarator in &decl.declarations {
            let (Some(binding), Some(init)) =
                (declarator.id.get_binding_identifier(), &declarator.init)
            else {
                continue;
            };
            let value = pattern_value(init, &consts, 0);
            consts.values.insert(binding.name.to_string(), value);
        }
    }
    consts
}

fn peel_type_wrappers<'a, 'b>(expr: &'b Expression<'a>) -> &'b Expression<'a> {
    match expr {
        Expression::ParenthesizedExpression(inner) => peel_type_wrappers(&inner.expression),
        Expression::TSAsExpression(inner) => peel_type_wrappers(&inner.expression),
        Expression::TSSatisfiesExpression(inner) => peel_type_wrappers(&inner.expression),
        Expression::TSNonNullExpression(inner) => peel_type_wrappers(&inner.expression),
        _ => expr,
    }
}

fn pattern_value(expr: &Expression<'_>, consts: &Consts, depth: usize) -> PatternValue {
    let open = PatternValue {
        patterns: Vec::new(),
        open: true,
    };
    if depth > CONST_DEPTH_LIMIT {
        return open;
    }
    let expr = peel_type_wrappers(expr);
    if let Some(pattern) = try_extract_static_string(expr) {
        return PatternValue {
            patterns: vec![pattern],
            open: false,
        };
    }
    match expr {
        Expression::StaticMemberExpression(member)
            if member.property.name.as_str() == "include"
                && is_config_defaults(&member.object, consts) =>
        {
            PatternValue {
                patterns: default_include(),
                open: false,
            }
        }
        Expression::Identifier(id) => consts.values.get(id.name.as_str()).cloned().unwrap_or(open),
        Expression::ConditionalExpression(cond) => {
            let mut value = pattern_value(&cond.consequent, consts, depth + 1);
            let other = pattern_value(&cond.alternate, consts, depth + 1);
            append_missing(&mut value.patterns, &other.patterns);
            value.open |= other.open;
            value
        }
        Expression::ArrayExpression(arr) => {
            let mut value = PatternValue::default();
            for elem in &arr.elements {
                let part = match elem {
                    ArrayExpressionElement::SpreadElement(spread) => {
                        pattern_value(&spread.argument, consts, depth + 1)
                    }
                    ArrayExpressionElement::Elision(_) => continue,
                    _ => match elem.as_expression() {
                        Some(inner) => pattern_value(inner, consts, depth + 1),
                        None => PatternValue {
                            patterns: Vec::new(),
                            open: true,
                        },
                    },
                };
                append_missing(&mut value.patterns, &part.patterns);
                value.open |= part.open;
            }
            value
        }
        _ => open,
    }
}

fn is_config_defaults(object: &Expression<'_>, consts: &Consts) -> bool {
    let Expression::Identifier(id) = peel_type_wrappers(object) else {
        return false;
    };
    consts
        .imports
        .get(id.name.as_str())
        .is_some_and(|(module, export)| {
            export == "configDefaults" && matches!(module.as_str(), "vitest/config" | "vitest")
        })
}

/// Return Vitest's default `include` globs as owned strings.
fn default_include() -> Vec<String> {
    DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect()
}

fn default_exclude() -> Vec<String> {
    DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect()
}

/// Return an empty `VitestConfig` with default `include` and `exclude` globs.
fn empty_config() -> VitestConfig {
    VitestConfig {
        file_refs: vec![],
        include: default_include(),
        exclude: default_exclude(),
        include_source: vec![],
        benchmark_include: vec![],
        benchmark_exclude: vec![],
        typecheck_include: vec![],
        typecheck_exclude: vec![],
        resolve_aliases: vec![],
        test_aliases: vec![],
        projects: vec![],
        skipped: vec![],
    }
}
