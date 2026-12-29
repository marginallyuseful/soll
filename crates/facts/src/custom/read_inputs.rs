//! `ReadInputsCollector` records the files that a test or a source module reads without an import.

use std::collections::{BTreeSet, HashMap, HashSet};

use oxc_ast::ast::{
    Argument, BindingPattern, CallExpression, ExportAllDeclaration, ExportNamedDeclaration,
    Expression, ImportDeclaration, ImportDeclarationSpecifier, ImportExpression, NewExpression,
    ObjectProperty, ObjectPropertyKind, Program, TSExternalModuleReference, TSImportType,
    TemplateLiteral, VariableDeclarator,
};
use oxc_ast_visit::{walk, Visit};
use oxc_span::{GetSpan, Span};
use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Path literals of a test file, each a candidate input file or directory.
pub const TEST_INPUT_LITERALS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("test_input_literals", TypeTag::VecString);

/// Path literals that are the path argument of an fs or bundler call of a test
/// file, in the form that [`TEST_INPUT_LITERALS`] holds them. A path without a
/// `/` has the trailing `/` of its second entry. A test file that imports
/// `child_process` has each of its literals in this list. Any other literal of
/// [`TEST_INPUT_LITERALS`] that is not in this list did not come from such a
/// call.
pub const TEST_PATH_ARGUMENT_LITERALS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("test_path_argument_literals", TypeTag::VecString);

/// Runtime behaviours of a test file that read files without a path literal.
/// The values are [`UNNAMED_SNAPSHOT`], [`IMAGE_SNAPSHOT`],
/// [`IMAGE_SNAPSHOT_ANY_NAME`] and [`TYPE_CHECKER`].
pub const TEST_RUNTIME_KINDS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("test_runtime_kinds", TypeTag::VecString);

/// Snapshot settings of a Playwright or vitest config file. Each entry is
/// `template=<value>`, `snapshot_dir=<value>` or `test_dir=<value>` for a literal value,
/// or `template_dynamic`, `snapshot_dir_dynamic` or `resolver` for a value that is not a literal.
pub const SNAPSHOT_CONFIG: AnnotationKey<Vec<String>> =
    AnnotationKey::new("snapshot_config", TypeTag::VecString);

/// A `toHaveScreenshot`, `toMatchScreenshot` or `toMatchSnapshot` call with any argument.
pub const SNAPSHOT_MATCHER: &str = "snapshot_matcher";

/// A `toHaveScreenshot` or `toMatchScreenshot` call with any argument.
pub const SCREENSHOT_MATCHER: &str = "screenshot_matcher";

/// An import of a `@playwright/` package.
pub const PLAYWRIGHT_IMPORT: &str = "playwright_import";

/// Prefix of the entries that give the literal project argument of a type checker run.
pub const TYPE_CHECKER_PROJECT_PREFIX: &str = "type_checker_project=";

/// Prefix of the entries that give a literal project of a `tsc -b` run, `.` when it has none.
pub const TYPE_CHECKER_BUILD_PREFIX: &str = "type_checker_build=";

/// Prefix of the entries that give the literal `cwd` option of a type checker run.
pub const TYPE_CHECKER_CWD_PREFIX: &str = "type_checker_cwd=";

/// A `toHaveScreenshot`, `toMatchScreenshot` or `toMatchSnapshot` call without a literal name.
pub const UNNAMED_SNAPSHOT: &str = "unnamed_snapshot";

/// A `toMatchImageSnapshot` call.
pub const IMAGE_SNAPSHOT: &str = "image_snapshot";

/// A `toMatchImageSnapshot` call whose `customSnapshotIdentifier` is not a literal.
pub const IMAGE_SNAPSHOT_ANY_NAME: &str = "image_snapshot_any_name";

/// A process call that starts `tsc`, `tsgo` or `vue-tsc`.
pub const TYPE_CHECKER: &str = "type_checker";

/// A type checker call without a literal project, or with an argument or option that is not a literal.
pub const TYPE_CHECKER_OPEN: &str = "type_checker_open";

/// A type checker call whose options object has a spread, so the options can change the `cwd`.
pub const TYPE_CHECKER_SPREAD: &str = "type_checker_spread";

/// Path literals of a source module that start at the module itself, as in
/// `join(import.meta.dirname, "..", "db")` or `new URL("../db", import.meta.url)`.
pub const MODULE_ANCHORED_LITERALS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("module_anchored_literals", TypeTag::VecString);

/// Path literals of a source module from a `join` or `resolve` call whose base
/// is not the location of the module.
pub const MODULE_UNANCHORED_LITERALS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("module_unanchored_literals", TypeTag::VecString);

/// Set on a test file that scans, reads or bundles a path that is not a literal.
pub const TEST_SCANS_PACKAGE: AnnotationKey<bool> =
    AnnotationKey::new("test_scans_package", TypeTag::Bool);

const TEST_FILE_GLOBS: [&str; 5] = [
    "**/*.test.*",
    "**/*.spec.*",
    "**/test/**/*",
    "**/tests/**/*",
    "**/__tests__/**/*",
];

const TEST_ENTRY_GLOBS: [&str; 2] = ["**/*.test.*", "**/*.spec.*"];

const INPUT_CALLS: [&str; 18] = [
    "readdir",
    "readdirSync",
    "opendir",
    "opendirSync",
    "glob",
    "globSync",
    "globby",
    "globbySync",
    "sync",
    "fg",
    "fastGlob",
    "readFile",
    "readFileSync",
    "createReadStream",
    "build",
    "createServer",
    "rollup",
    "webpack",
];

const INPUT_MODULES: [&str; 13] = [
    "node:fs",
    "fs",
    "node:fs/promises",
    "fs/promises",
    "fast-glob",
    "tinyglobby",
    "globby",
    "glob",
    "vite",
    "rollup",
    "esbuild",
    "webpack",
    "tsdown",
];

const CHILD_PROCESS_MODULES: [&str; 2] = ["node:child_process", "child_process"];

const PATH_JOINS: [&str; 2] = ["join", "resolve"];

const PATH_MODULES: [&str; 2] = ["node:path", "path"];

const MODULE_TEXT_MARKERS: [&str; 5] = ["join", "resolve", "URL", "Worker", "child_process"];

const PROCESS_CALLS: [&str; 5] = ["fork", "spawn", "spawnSync", "execFile", "execFileSync"];

const SNAPSHOT_MATCHERS: [&str; 3] = ["toHaveScreenshot", "toMatchScreenshot", "toMatchSnapshot"];

const MATCHER_MARKERS: [&str; 4] = [
    "toHaveScreenshot",
    "toMatchScreenshot",
    "toMatchSnapshot",
    "toMatchImageSnapshot",
];

const COMMAND_CALLS: [&str; 7] = [
    "exec",
    "execSync",
    "spawn",
    "spawnSync",
    "execFile",
    "execFileSync",
    "execa",
];

const TYPE_CHECKERS: [&str; 3] = ["tsc", "tsgo", "vue-tsc"];

const PLAYWRIGHT_MARKER: &str = "playwright/";

const UNKNOWN: char = '\u{0}';

const WORKER_CONSTRUCTORS: [&str; 2] = ["Worker", "SharedWorker"];

const COMPILED_EXTENSIONS: [&str; 3] = [".js", ".mjs", ".cjs"];

/// Records path literals and non-literal input calls of test files.
///
/// A string literal, a `new URL(literal, import.meta.url)` and a
/// `join`/`resolve` of a base with literal segments give one entry of
/// [`TEST_INPUT_LITERALS`]. The module specifier of an import declaration, of
/// `export ... from`, of `export * from`, of a dynamic `import()`, of
/// `require()`, of `import x = require()` and of a TypeScript `import()` type
/// gives no entry, because a module specifier is no file read and the import
/// graph already covers it. Any other literal keeps its entry, also the
/// argument of `require.resolve` and of a mock call. A file system scan, read
/// or bundler call whose first argument has no literal path sets
/// [`TEST_SCANS_PACKAGE`] on a test entry file (`*.test.*` or `*.spec.*`),
/// never on a helper. The call counts
/// only when its callee is bound to an import or a `require` of a file system
/// or bundler module, or is a member of such a binding. The literal path of
/// such a call that has no `/` gets a second entry with a trailing `/`, so
/// that it still names a directory. Each literal path of such a call also gives
/// one entry of [`TEST_PATH_ARGUMENT_LITERALS`].
///
/// A test file that has a value import or a `require` of `node:child_process`
/// or `child_process` spawns a process that reads the files of the package at
/// run time, so each of its literals also gives one entry of
/// [`TEST_PATH_ARGUMENT_LITERALS`], without the trailing `/` entry.
///
/// A source module outside the test globs gives only the path literals of
/// `join` and `resolve` calls that are bound to `node:path` or `path`, and of
/// `new URL(literal, import.meta.url)`. A literal whose base is
/// `import.meta.dirname`, `__dirname` or `import.meta.url` gives an entry of
/// [`MODULE_ANCHORED_LITERALS`]. A literal of a `join` or `resolve` call with
/// another base gives an entry of [`MODULE_UNANCHORED_LITERALS`]. Plain string
/// literals of a source module give no entry, except the literal of a compiled
/// script (`.js`, `.mjs` or `.cjs`) as the first argument of `new Worker` or
/// `new SharedWorker`, and, in a module that mentions `child_process`, as an
/// argument or an array element of `fork`, `spawn`, `spawnSync`, `execFile` or
/// `execFileSync`. These give an entry of [`MODULE_UNANCHORED_LITERALS`].
#[derive(Debug)]
pub struct ReadInputsCollector {
    filter: FileFilter,
    entries: FileFilter,
}

impl ReadInputsCollector {
    /// Creates a new `ReadInputsCollector` for test files and test directories.
    pub fn new() -> Self {
        Self {
            filter: FileFilter::Glob(TEST_FILE_GLOBS.iter().map(|g| g.to_string()).collect()),
            entries: FileFilter::Glob(TEST_ENTRY_GLOBS.iter().map(|g| g.to_string()).collect()),
        }
    }
}

impl Default for ReadInputsCollector {
    /// Returns a new `ReadInputsCollector`.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for ReadInputsCollector {
    fn name(&self) -> &str {
        "ReadInputs"
    }

    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return output;
        };
        if is_snapshot_config(ctx.path.as_str()) {
            let mut visitor = SnapshotConfigVisitor::default();
            visitor.visit_program(program);
            visitor.entries.sort_unstable();
            visitor.entries.dedup();
            if !visitor.entries.is_empty() {
                output.annotations.set(&SNAPSHOT_CONFIG, &visitor.entries);
            }
        }
        if !self.filter.matches(ctx.path) {
            collect_module(ctx.source, program, &mut output);
            collect_helper_kinds(ctx.source, program, &mut output);
            return output;
        }
        let mut bindings = ImportBindings::default();
        bindings.visit_program(program);
        let spawns_processes = bindings.spawns_processes;
        let mut visitor = InputVisitor {
            bindings,
            ..InputVisitor::default()
        };
        visitor.visit_program(program);
        let mut literals = visitor.literals;
        literals.sort_unstable();
        literals.dedup();
        if !literals.is_empty() {
            output.annotations.set(&TEST_INPUT_LITERALS, &literals);
        }
        let mut path_arguments = visitor.path_arguments;
        if spawns_processes {
            path_arguments.extend(literals.iter().cloned());
        }
        path_arguments.sort_unstable();
        path_arguments.dedup();
        if !path_arguments.is_empty() {
            output
                .annotations
                .set(&TEST_PATH_ARGUMENT_LITERALS, &path_arguments);
        }
        if !visitor.kinds.is_empty() {
            let kinds: Vec<String> = visitor.kinds.iter().cloned().collect();
            output.annotations.set(&TEST_RUNTIME_KINDS, &kinds);
        }
        if visitor.scans_package && self.entries.matches(ctx.path) {
            output.annotations.set(&TEST_SCANS_PACKAGE, &true);
        }
        output
    }
}

const SNAPSHOT_CONFIG_PREFIXES: [&str; 4] = [
    "playwright.config.",
    "vitest.config.",
    "vite.config.",
    "vitest.workspace.",
];

fn is_snapshot_config(path: &str) -> bool {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    SNAPSHOT_CONFIG_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

#[derive(Default)]
struct SnapshotConfigVisitor {
    entries: Vec<String>,
}

impl<'a> Visit<'a> for SnapshotConfigVisitor {
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        if let Some(key) = property.key.static_name() {
            let literal = string_value(&property.value);
            let (name, dynamic) = match key.as_ref() {
                "snapshotPathTemplate" => ("template", "template_dynamic"),
                "snapshotDir" => ("snapshot_dir", "snapshot_dir_dynamic"),
                "testDir" => ("test_dir", "test_dir_dynamic"),
                "resolveScreenshotPath" => {
                    self.entries.push("resolver".to_string());
                    ("", "")
                }
                _ => ("", ""),
            };
            if !name.is_empty() {
                self.entries.push(match literal {
                    Some(value) => format!("{name}={value}"),
                    None => dynamic.to_string(),
                });
            }
        }
        walk::walk_object_property(self, property);
    }
}

fn collect_helper_kinds(source: &str, program: &Program<'_>, output: &mut CollectorOutput) {
    if !MATCHER_MARKERS.iter().any(|marker| source.contains(marker))
        && !source.contains(PLAYWRIGHT_MARKER)
    {
        return;
    }
    let mut visitor = InputVisitor::default();
    visitor.visit_program(program);
    visitor.kinds.retain(|kind| {
        kind != TYPE_CHECKER
            && kind != TYPE_CHECKER_OPEN
            && kind != TYPE_CHECKER_SPREAD
            && !kind.starts_with(TYPE_CHECKER_PROJECT_PREFIX)
            && !kind.starts_with(TYPE_CHECKER_BUILD_PREFIX)
            && !kind.starts_with(TYPE_CHECKER_CWD_PREFIX)
    });
    if !visitor.kinds.is_empty() {
        let kinds: Vec<String> = visitor.kinds.into_iter().collect();
        output.annotations.set(&TEST_RUNTIME_KINDS, &kinds);
    }
}

fn collect_module(source: &str, program: &Program<'_>, output: &mut CollectorOutput) {
    if !MODULE_TEXT_MARKERS
        .iter()
        .any(|marker| source.contains(marker))
    {
        return;
    }
    let mut bindings = PathBindings::default();
    bindings.visit_program(program);
    let mut visitor = ModuleVisitor {
        bindings,
        spawns_processes: source.contains("child_process"),
        ..ModuleVisitor::default()
    };
    visitor.visit_program(program);
    for (key, mut literals) in [
        (&MODULE_ANCHORED_LITERALS, visitor.anchored),
        (&MODULE_UNANCHORED_LITERALS, visitor.unanchored),
    ] {
        literals.sort_unstable();
        literals.dedup();
        if !literals.is_empty() {
            output.annotations.set(key, &literals);
        }
    }
}

enum Binding {
    Module { callable: bool },
    Export(String),
}

#[derive(Default)]
struct ImportBindings {
    by_local: HashMap<String, Binding>,
    spawns_processes: bool,
    process_names: HashMap<String, &'static str>,
    regular_expressions: HashSet<String>,
}

#[derive(Default)]
struct InputVisitor {
    bindings: ImportBindings,
    specifiers: HashSet<Span>,
    literals: Vec<String>,
    path_arguments: Vec<String>,
    scans_package: bool,
    kinds: BTreeSet<String>,
}

impl InputVisitor {
    fn push_path_argument(&mut self, path: String) {
        let path = if path.contains('/') {
            path
        } else {
            let directory = format!("{path}/");
            self.literals.push(directory.clone());
            directory
        };
        self.path_arguments.push(path);
    }

    fn note_playwright(&mut self, module: &str) {
        if module.starts_with("@playwright/")
            || module == "playwright/test"
            || module.starts_with("playwright/test/")
        {
            self.kinds.insert(PLAYWRIGHT_IMPORT.to_string());
        }
    }

    fn record_runtime_kinds(&mut self, call: &CallExpression<'_>) {
        let name = callee_name(call).unwrap_or_default();
        let first = call.arguments.first().and_then(Argument::as_expression);
        if SNAPSHOT_MATCHERS.contains(&name) {
            self.kinds.insert(SNAPSHOT_MATCHER.to_string());
            if name != "toMatchSnapshot" {
                self.kinds.insert(SCREENSHOT_MATCHER.to_string());
            }
            let named = first.is_some_and(|argument| {
                string_value(argument).is_some()
                    || matches!(
                        argument.get_inner_expression(),
                        Expression::ArrayExpression(_)
                    )
            });
            if !named {
                self.kinds.insert(UNNAMED_SNAPSHOT.to_string());
            }
        }
        if name == "toMatchImageSnapshot" {
            self.kinds.insert(IMAGE_SNAPSHOT.to_string());
            let identifier =
                first.and_then(|options| object_property(options, "customSnapshotIdentifier"));
            if identifier.is_some_and(|value| string_value(value).is_none()) {
                self.kinds.insert(IMAGE_SNAPSHOT_ANY_NAME.to_string());
            }
        }
        if let Some(tokens) = self
            .bindings
            .command_name(call)
            .and_then(|_| command_tokens(call))
        {
            self.record_type_checker(call, &tokens);
        }
    }

    fn record_type_checker(&mut self, call: &CallExpression<'_>, tokens: &[String]) {
        let mut found = false;
        for arguments in checker_arguments(tokens) {
            found = true;
            for project in build_projects(&arguments) {
                self.kinds
                    .insert(format!("{TYPE_CHECKER_BUILD_PREFIX}{project}"));
            }
            match segment_projects(&arguments) {
                Some(projects) => {
                    for project in projects {
                        self.kinds
                            .insert(format!("{TYPE_CHECKER_PROJECT_PREFIX}{project}"));
                    }
                }
                None => {
                    self.kinds.insert(TYPE_CHECKER_OPEN.to_string());
                }
            }
        }
        if !found {
            return;
        }
        self.kinds.insert(TYPE_CHECKER.to_string());
        for argument in call.arguments.iter().skip(1) {
            let Some(option) = argument.as_expression() else {
                self.kinds.insert(TYPE_CHECKER_OPEN.to_string());
                continue;
            };
            if matches!(
                option.get_inner_expression(),
                Expression::Identifier(_)
                    | Expression::StaticMemberExpression(_)
                    | Expression::ComputedMemberExpression(_)
                    | Expression::CallExpression(_)
                    | Expression::ConditionalExpression(_)
            ) {
                self.kinds.insert(TYPE_CHECKER_OPEN.to_string());
                continue;
            }
            if has_spread(option) {
                self.kinds.insert(TYPE_CHECKER_SPREAD.to_string());
            }
            let Some(value) = object_property(option, "cwd") else {
                continue;
            };
            match working_folder(value) {
                Some(cwd) => {
                    self.kinds.insert(format!("{TYPE_CHECKER_CWD_PREFIX}{cwd}"));
                }
                None => {
                    self.kinds.insert(TYPE_CHECKER_OPEN.to_string());
                }
            }
        }
    }

    fn skip_specifier(&mut self, expression: &Expression<'_>) {
        let expression = expression.get_inner_expression();
        if string_value(expression).is_some() {
            self.specifiers.insert(expression.span());
        }
    }
}

fn required_source(call: &CallExpression<'_>) -> Option<String> {
    let Expression::Identifier(callee) = call.callee.get_inner_expression() else {
        return None;
    };
    if callee.name.as_str() != "require" {
        return None;
    }
    string_value(call.arguments.first()?.as_expression()?)
}

fn required_module(call: &CallExpression<'_>) -> Option<String> {
    required_source(call).filter(|module| INPUT_MODULES.contains(&module.as_str()))
}

impl ImportBindings {
    fn command_name(&self, call: &CallExpression<'_>) -> Option<&'static str> {
        match call.callee.get_inner_expression() {
            Expression::Identifier(identifier) => self
                .process_names
                .get(identifier.name.as_str())
                .copied()
                .or_else(|| command_call(identifier.name.as_str())),
            Expression::StaticMemberExpression(member) => {
                command_call(member.property.name.as_str())
                    .filter(|_| !self.is_regular_expression(&member.object))
            }
            Expression::CallExpression(promised) if callee_name(promised) == Some("promisify") => {
                self.promised_name(promised)
            }
            _ => None,
        }
    }

    fn promised_name(&self, promised: &CallExpression<'_>) -> Option<&'static str> {
        match promised
            .arguments
            .first()?
            .as_expression()?
            .get_inner_expression()
        {
            Expression::Identifier(identifier) => self
                .process_names
                .get(identifier.name.as_str())
                .copied()
                .or_else(|| command_call(identifier.name.as_str())),
            Expression::StaticMemberExpression(member) => {
                command_call(member.property.name.as_str())
            }
            _ => None,
        }
    }

    fn is_regular_expression(&self, object: &Expression<'_>) -> bool {
        match object.get_inner_expression() {
            Expression::RegExpLiteral(_) => true,
            Expression::Identifier(identifier) => {
                self.regular_expressions.contains(identifier.name.as_str())
            }
            Expression::NewExpression(new) => is_regular_expression_constructor(new),
            _ => false,
        }
    }

    fn bind_process_names(&mut self, pattern: &BindingPattern<'_>) {
        let BindingPattern::ObjectPattern(object) = pattern else {
            return;
        };
        for property in &object.properties {
            let (Some(key), BindingPattern::BindingIdentifier(local)) =
                (property.key.static_name(), &property.value)
            else {
                continue;
            };
            if let Some(name) = command_call(&key) {
                self.process_names.insert(local.name.to_string(), name);
            }
        }
    }

    fn bind_required(&mut self, pattern: &BindingPattern<'_>) {
        match pattern {
            BindingPattern::BindingIdentifier(local) => {
                self.by_local
                    .insert(local.name.to_string(), Binding::Module { callable: true });
            }
            BindingPattern::ObjectPattern(object) => {
                for property in &object.properties {
                    let (Some(key), BindingPattern::BindingIdentifier(local)) =
                        (property.key.static_name(), &property.value)
                    else {
                        continue;
                    };
                    self.by_local
                        .insert(local.name.to_string(), Binding::Export(key.to_string()));
                }
            }
            _ => {}
        }
    }

    fn is_module_member(&self, object: &Expression<'_>) -> bool {
        match object.get_inner_expression() {
            Expression::Identifier(identifier) => {
                self.by_local.contains_key(identifier.name.as_str())
            }
            Expression::StaticMemberExpression(member) => self.is_module_member(&member.object),
            Expression::CallExpression(call) => required_module(call).is_some(),
            _ => false,
        }
    }

    fn is_input_call(&self, call: &CallExpression<'_>) -> bool {
        match call.callee.get_inner_expression() {
            Expression::Identifier(identifier) => {
                match self.by_local.get(identifier.name.as_str()) {
                    Some(Binding::Module { callable }) => *callable,
                    Some(Binding::Export(name)) => INPUT_CALLS.contains(&name.as_str()),
                    None => false,
                }
            }
            Expression::StaticMemberExpression(member) => {
                INPUT_CALLS.contains(&member.property.name.as_str())
                    && self.is_module_member(&member.object)
            }
            _ => false,
        }
    }
}

impl<'a> Visit<'a> for ImportBindings {
    fn visit_import_declaration(&mut self, declaration: &ImportDeclaration<'a>) {
        if declaration.import_kind.is_type() {
            return;
        }
        if CHILD_PROCESS_MODULES.contains(&declaration.source.value.as_str()) {
            self.spawns_processes = true;
            for specifier in declaration.specifiers.iter().flatten() {
                if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier {
                    if let (false, Some(name)) = (
                        named.import_kind.is_type(),
                        command_call(named.imported.name().as_str()),
                    ) {
                        self.process_names
                            .insert(named.local.name.to_string(), name);
                    }
                }
            }
        }
        if !INPUT_MODULES.contains(&declaration.source.value.as_str()) {
            return;
        }
        for specifier in declaration.specifiers.iter().flatten() {
            let (local, binding) = match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(named)
                    if !named.import_kind.is_type() =>
                {
                    (
                        &named.local,
                        Binding::Export(named.imported.name().to_string()),
                    )
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => {
                    (&default.local, Binding::Module { callable: true })
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) => {
                    (&namespace.local, Binding::Module { callable: false })
                }
                ImportDeclarationSpecifier::ImportSpecifier(_) => continue,
            };
            self.by_local.insert(local.name.to_string(), binding);
        }
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        let init = declarator
            .init
            .as_ref()
            .map(Expression::get_inner_expression);
        if let Some(Expression::CallExpression(call)) = init {
            if required_module(call).is_some() {
                self.bind_required(&declarator.id);
            }
            if required_source(call)
                .is_some_and(|module| CHILD_PROCESS_MODULES.contains(&module.as_str()))
            {
                self.bind_process_names(&declarator.id);
            }
            if callee_name(call) == Some("promisify") {
                if let (Some(name), BindingPattern::BindingIdentifier(local)) =
                    (self.promised_name(call), &declarator.id)
                {
                    self.process_names.insert(local.name.to_string(), name);
                }
            }
        }
        if let BindingPattern::BindingIdentifier(local) = &declarator.id {
            let is_expression = match init {
                Some(Expression::RegExpLiteral(_)) => true,
                Some(Expression::NewExpression(new)) => is_regular_expression_constructor(new),
                _ => false,
            };
            if is_expression {
                self.regular_expressions.insert(local.name.to_string());
            }
        }
        walk::walk_variable_declarator(self, declarator);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.spawns_processes |= required_source(call)
            .is_some_and(|module| CHILD_PROCESS_MODULES.contains(&module.as_str()));
        walk::walk_call_expression(self, call);
    }
}

fn command_call(name: &str) -> Option<&'static str> {
    COMMAND_CALLS.iter().find(|call| **call == name).copied()
}

fn is_regular_expression_constructor(new: &NewExpression<'_>) -> bool {
    matches!(
        new.callee.get_inner_expression(),
        Expression::Identifier(identifier) if identifier.name == "RegExp"
    )
}

fn callee_name<'a>(call: &'a CallExpression<'_>) -> Option<&'a str> {
    match call.callee.get_inner_expression() {
        Expression::Identifier(identifier) => Some(identifier.name.as_str()),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        _ => None,
    }
}

fn command_text(expression: &Expression<'_>) -> Option<String> {
    match expression.get_inner_expression() {
        Expression::StringLiteral(literal) => Some(literal.value.to_string()),
        Expression::TemplateLiteral(template) => {
            let mut text = String::new();
            for (index, quasi) in template.quasis.iter().enumerate() {
                if index > 0 {
                    text.push(UNKNOWN);
                }
                text.push_str(quasi.value.cooked.as_ref()?.as_str());
            }
            Some(text)
        }
        Expression::BinaryExpression(binary) if binary.operator.is_arithmetic() => {
            let mut text = command_text(&binary.left)?;
            text.push_str(&command_text(&binary.right).unwrap_or_else(|| UNKNOWN.to_string()));
            Some(text)
        }
        _ => None,
    }
}

fn shell_tokens(text: &str, tokens: &mut Vec<String>) {
    let separated = text
        .replace("&&", " ; ")
        .replace("||", " ; ")
        .replace(['|', ';', '&', '\n'], " ; ");
    tokens.extend(
        separated
            .split_whitespace()
            .map(|token| token.trim_matches(['"', '\'']).to_string()),
    );
}

fn command_tokens(call: &CallExpression<'_>) -> Option<Vec<String>> {
    let text = command_text(call.arguments.first()?.as_expression()?)?;
    let mut tokens = Vec::new();
    shell_tokens(&text, &mut tokens);
    if let Some(argument) = call.arguments.get(1) {
        match argument
            .as_expression()
            .map(Expression::get_inner_expression)
        {
            Some(Expression::ArrayExpression(array)) => {
                for element in &array.elements {
                    match element.as_expression().and_then(command_text) {
                        Some(text) => shell_tokens(&text, &mut tokens),
                        None => tokens.push(UNKNOWN.to_string()),
                    }
                }
            }
            Some(Expression::ObjectExpression(_))
            | Some(Expression::ArrowFunctionExpression(_))
            | Some(Expression::FunctionExpression(_)) => {}
            _ => tokens.push(UNKNOWN.to_string()),
        }
    }
    Some(tokens)
}

fn is_checker_word(token: &str) -> bool {
    TYPE_CHECKERS.contains(&token.rsplit('/').next().unwrap_or(token))
}

fn checker_arguments(tokens: &[String]) -> Vec<Vec<String>> {
    tokens
        .split(|token| token == ";")
        .filter_map(|segment| {
            let position = segment.iter().position(|token| is_checker_word(token))?;
            Some(segment[position + 1..].to_vec())
        })
        .collect()
}

fn is_open_value(value: &str) -> bool {
    value.is_empty()
        || value.starts_with('-')
        || value.contains(|character: char| matches!(character, UNKNOWN | '$' | '`' | '*' | '?'))
}

fn build_projects(arguments: &[String]) -> Vec<String> {
    if arguments.iter().any(|argument| argument.contains(UNKNOWN))
        || !arguments
            .iter()
            .any(|argument| argument == "-b" || argument == "--build")
    {
        return Vec::new();
    }
    let projects: Vec<&String> = arguments
        .iter()
        .filter(|argument| !argument.starts_with('-'))
        .collect();
    if projects.iter().any(|project| is_open_value(project)) {
        return Vec::new();
    }
    if projects.is_empty() {
        return vec![".".to_string()];
    }
    projects.into_iter().cloned().collect()
}

fn segment_projects(arguments: &[String]) -> Option<Vec<String>> {
    if arguments.iter().any(|argument| argument.contains(UNKNOWN)) {
        return None;
    }
    let mut projects = Vec::new();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        let value = if word == "-b" || word == "--build" {
            return None;
        } else if word == "-p" || word == "--project" {
            words.next()?.as_str()
        } else if let Some(value) = word.strip_prefix("--project=") {
            value
        } else {
            continue;
        };
        if is_open_value(value) {
            return None;
        }
        projects.push(value.to_string());
    }
    (!projects.is_empty()).then_some(projects)
}

fn working_folder(value: &Expression<'_>) -> Option<String> {
    if let Some(folder) = string_value(value) {
        return Some(folder);
    }
    match value.get_inner_expression() {
        Expression::CallExpression(joined) => joined_literal(joined),
        Expression::Identifier(identifier) if identifier.name == "__dirname" => {
            Some(".".to_string())
        }
        member @ Expression::StaticMemberExpression(_) if is_import_meta_dirname(member) => {
            Some(".".to_string())
        }
        _ => None,
    }
}

fn is_import_meta_dirname(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::StaticMemberExpression(member)
            if member.property.name == "dirname" && is_import_meta(&member.object)
    )
}

fn has_spread(expression: &Expression<'_>) -> bool {
    let Expression::ObjectExpression(object) = expression.get_inner_expression() else {
        return false;
    };
    object
        .properties
        .iter()
        .any(|property| matches!(property, ObjectPropertyKind::SpreadProperty(_)))
}

fn object_property<'a, 'b>(
    expression: &'b Expression<'a>,
    name: &str,
) -> Option<&'b Expression<'a>> {
    let Expression::ObjectExpression(object) = expression.get_inner_expression() else {
        return None;
    };
    object
        .properties
        .iter()
        .find_map(|property| match property {
            ObjectPropertyKind::ObjectProperty(property)
                if property.key.static_name().is_some_and(|key| key == name) =>
            {
                Some(&property.value)
            }
            _ => None,
        })
}

fn plain_template(template: &TemplateLiteral<'_>) -> Option<String> {
    if !template.expressions.is_empty() {
        return None;
    }
    template
        .quasis
        .first()
        .and_then(|quasi| quasi.value.cooked.as_ref())
        .map(|cooked| cooked.to_string())
}

fn string_value(expression: &Expression<'_>) -> Option<String> {
    match expression.get_inner_expression() {
        Expression::StringLiteral(literal) => Some(literal.value.to_string()),
        Expression::TemplateLiteral(template) => plain_template(template),
        _ => None,
    }
}

fn url_literal(new: &NewExpression<'_>) -> Option<String> {
    let Expression::Identifier(callee) = new.callee.get_inner_expression() else {
        return None;
    };
    if callee.name.as_str() != "URL" {
        return None;
    }
    string_value(new.arguments.first()?.as_expression()?)
}

fn joined_literal(call: &CallExpression<'_>) -> Option<String> {
    if !PATH_JOINS.contains(&callee_name(call)?) {
        return None;
    }
    joined_segments(call)
}

fn joined_segments(call: &CallExpression<'_>) -> Option<String> {
    if call.arguments.len() < 2 {
        return None;
    }
    let segments: Option<Vec<String>> = call
        .arguments
        .iter()
        .skip(1)
        .map(|argument| string_value(argument.as_expression()?))
        .collect();
    Some(segments?.join("/"))
}

fn literal_path(argument: &Argument<'_>) -> Option<String> {
    let expression = argument.as_expression()?.get_inner_expression();
    if let Some(value) = string_value(expression) {
        return Some(value);
    }
    match expression {
        Expression::NewExpression(new) => url_literal(new),
        Expression::CallExpression(call) if callee_name(call) == Some("fileURLToPath") => {
            literal_path(call.arguments.first()?)
        }
        Expression::CallExpression(call) => joined_literal(call),
        _ => None,
    }
}

#[derive(Default)]
struct PathBindings {
    callables: HashSet<String>,
    namespaces: HashSet<String>,
}

impl PathBindings {
    fn bind_required(&mut self, pattern: &BindingPattern<'_>) {
        match pattern {
            BindingPattern::BindingIdentifier(local) => {
                self.namespaces.insert(local.name.to_string());
            }
            BindingPattern::ObjectPattern(object) => {
                for property in &object.properties {
                    let (Some(key), BindingPattern::BindingIdentifier(local)) =
                        (property.key.static_name(), &property.value)
                    else {
                        continue;
                    };
                    if PATH_JOINS.contains(&&*key) {
                        self.callables.insert(local.name.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    fn is_path_join(&self, call: &CallExpression<'_>) -> bool {
        match call.callee.get_inner_expression() {
            Expression::Identifier(identifier) => self.callables.contains(identifier.name.as_str()),
            Expression::StaticMemberExpression(member) => {
                PATH_JOINS.contains(&member.property.name.as_str())
                    && matches!(
                        member.object.get_inner_expression(),
                        Expression::Identifier(object)
                            if self.namespaces.contains(object.name.as_str())
                    )
            }
            _ => false,
        }
    }
}

impl<'a> Visit<'a> for PathBindings {
    fn visit_import_declaration(&mut self, declaration: &ImportDeclaration<'a>) {
        if declaration.import_kind.is_type()
            || !PATH_MODULES.contains(&declaration.source.value.as_str())
        {
            return;
        }
        for specifier in declaration.specifiers.iter().flatten() {
            match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(named)
                    if !named.import_kind.is_type()
                        && PATH_JOINS.contains(&named.imported.name().as_str()) =>
                {
                    self.callables.insert(named.local.name.to_string());
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => {
                    self.namespaces.insert(default.local.name.to_string());
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) => {
                    self.namespaces.insert(namespace.local.name.to_string());
                }
                ImportDeclarationSpecifier::ImportSpecifier(_) => {}
            }
        }
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        if let Some(Expression::CallExpression(call)) = declarator
            .init
            .as_ref()
            .map(Expression::get_inner_expression)
        {
            if required_path(call) {
                self.bind_required(&declarator.id);
            }
        }
        walk::walk_variable_declarator(self, declarator);
    }
}

fn required_path(call: &CallExpression<'_>) -> bool {
    let Expression::Identifier(callee) = call.callee.get_inner_expression() else {
        return false;
    };
    callee.name.as_str() == "require"
        && call
            .arguments
            .first()
            .and_then(Argument::as_expression)
            .and_then(string_value)
            .is_some_and(|module| PATH_MODULES.contains(&module.as_str()))
}

fn is_import_meta(expression: &Expression<'_>) -> bool {
    matches!(
        expression.get_inner_expression(),
        Expression::MetaProperty(meta)
            if meta.meta.name.as_str() == "import" && meta.property.name.as_str() == "meta"
    )
}

fn is_module_location(expression: &Expression<'_>) -> bool {
    match expression.get_inner_expression() {
        Expression::Identifier(identifier) => identifier.name.as_str() == "__dirname",
        Expression::StaticMemberExpression(member) => {
            is_import_meta(&member.object)
                && matches!(member.property.name.as_str(), "dirname" | "url")
        }
        _ => false,
    }
}

fn module_url_literal(new: &NewExpression<'_>) -> Option<String> {
    let location = new.arguments.get(1)?.as_expression()?;
    if !is_module_location(location) {
        return None;
    }
    url_literal(new)
}

#[derive(Default)]
struct ModuleVisitor {
    bindings: PathBindings,
    spawns_processes: bool,
    anchored: Vec<String>,
    unanchored: Vec<String>,
}

fn compiled_value(expression: &Expression<'_>) -> Option<String> {
    string_value(expression)
        .filter(|value| COMPILED_EXTENSIONS.iter().any(|ext| value.ends_with(ext)))
}

fn compiled_literal(argument: &Argument<'_>) -> Option<String> {
    compiled_value(argument.as_expression()?)
}

fn process_scripts(call: &CallExpression<'_>) -> Vec<String> {
    let mut scripts = Vec::new();
    for argument in &call.arguments {
        match argument
            .as_expression()
            .map(Expression::get_inner_expression)
        {
            Some(Expression::ArrayExpression(array)) => {
                scripts.extend(
                    array
                        .elements
                        .iter()
                        .filter_map(|element| compiled_value(element.as_expression()?)),
                );
            }
            _ => scripts.extend(compiled_literal(argument)),
        }
    }
    scripts
}

fn worker_script(new: &NewExpression<'_>) -> Option<String> {
    let name = match new.callee.get_inner_expression() {
        Expression::Identifier(identifier) => identifier.name.as_str(),
        Expression::StaticMemberExpression(member) => member.property.name.as_str(),
        _ => return None,
    };
    if !WORKER_CONSTRUCTORS.contains(&name) {
        return None;
    }
    compiled_literal(new.arguments.first()?)
}

impl<'a> Visit<'a> for ModuleVisitor {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.bindings.is_path_join(call) {
            if let Some(joined) = joined_segments(call) {
                let anchored = call
                    .arguments
                    .first()
                    .and_then(Argument::as_expression)
                    .is_some_and(is_module_location);
                if anchored {
                    self.anchored.push(joined);
                } else {
                    self.unanchored.push(joined);
                }
            }
        }
        if self.spawns_processes
            && callee_name(call).is_some_and(|name| PROCESS_CALLS.contains(&name))
        {
            self.unanchored.extend(process_scripts(call));
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_new_expression(&mut self, new: &NewExpression<'a>) {
        if let Some(literal) = module_url_literal(new) {
            self.anchored.push(literal);
        }
        if let Some(script) = worker_script(new) {
            self.unanchored.push(script);
        }
        walk::walk_new_expression(self, new);
    }
}

impl<'a> Visit<'a> for InputVisitor {
    fn visit_string_literal(&mut self, literal: &oxc_ast::ast::StringLiteral<'a>) {
        if !self.specifiers.contains(&literal.span) {
            self.literals.push(literal.value.to_string());
        }
    }

    fn visit_template_literal(&mut self, template: &TemplateLiteral<'a>) {
        if !self.specifiers.contains(&template.span) {
            if let Some(value) = plain_template(template) {
                self.literals.push(value);
            }
        }
        walk::walk_template_literal(self, template);
    }

    fn visit_import_declaration(&mut self, declaration: &ImportDeclaration<'a>) {
        self.specifiers.insert(declaration.source.span);
        self.note_playwright(declaration.source.value.as_str());
        walk::walk_import_declaration(self, declaration);
    }

    fn visit_export_named_declaration(&mut self, declaration: &ExportNamedDeclaration<'a>) {
        if let Some(source) = &declaration.source {
            self.specifiers.insert(source.span);
            self.note_playwright(source.value.as_str());
        }
        walk::walk_export_named_declaration(self, declaration);
    }

    fn visit_export_all_declaration(&mut self, declaration: &ExportAllDeclaration<'a>) {
        self.specifiers.insert(declaration.source.span);
        self.note_playwright(declaration.source.value.as_str());
        walk::walk_export_all_declaration(self, declaration);
    }

    fn visit_import_expression(&mut self, import: &ImportExpression<'a>) {
        self.skip_specifier(&import.source);
        walk::walk_import_expression(self, import);
    }

    fn visit_ts_external_module_reference(&mut self, reference: &TSExternalModuleReference<'a>) {
        self.specifiers.insert(reference.expression.span);
        walk::walk_ts_external_module_reference(self, reference);
    }

    fn visit_ts_import_type(&mut self, import: &TSImportType<'a>) {
        self.specifiers.insert(import.source.span);
        walk::walk_ts_import_type(self, import);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Some(module) = required_source(call) {
            self.note_playwright(&module);
            if let Some(argument) = call.arguments.first().and_then(Argument::as_expression) {
                self.skip_specifier(argument);
            }
        }
        if let Some(joined) = joined_literal(call) {
            self.literals.push(joined);
        }
        self.record_runtime_kinds(call);
        if self.bindings.is_input_call(call) {
            match call.arguments.first().and_then(literal_path) {
                Some(path) => self.push_path_argument(path),
                None => self.scans_package = true,
            }
        }
        walk::walk_call_expression(self, call);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc_allocator::Allocator;
    use oxc_parser::Parser;
    use oxc_span::SourceType;
    use soll_core::{FileId, InternId, RootRelativePath};

    #[allow(clippy::disallowed_methods)]
    fn collect_output(path: &str, source: &str) -> CollectorOutput {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, source, SourceType::ts()).parse();
        let path = RootRelativePath::from_forward_slash(path);
        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &parsed.program,
                is_tsx: false,
            },
            source,
            path: &path,
            file_id: FileId::new(InternId(0)),
            imports: &[],
        };
        ReadInputsCollector::new().collect(&ctx, &mut Interner::new(), &mut DiagnosticBag::new())
    }

    fn collect(path: &str, source: &str) -> (Vec<String>, bool) {
        let output = collect_output(path, source);
        (
            output
                .annotations
                .get(&TEST_INPUT_LITERALS)
                .unwrap_or_default(),
            output
                .annotations
                .get(&TEST_SCANS_PACKAGE)
                .unwrap_or_default(),
        )
    }

    fn kinds(path: &str, source: &str) -> Vec<String> {
        collect_output(path, source)
            .annotations
            .get(&TEST_RUNTIME_KINDS)
            .unwrap_or_default()
    }

    #[test]
    fn read_inputs_collector_records_a_snapshot_call_without_a_name() {
        for call in [
            "expect(page).toHaveScreenshot()",
            "expect(page).toHaveScreenshot({ fullPage: true })",
            "expect(text).toMatchSnapshot()",
            "expect(box).toMatchScreenshot(name)",
        ] {
            let found = kinds("pkg/test/a.test.ts", &format!("{call};\n"));
            assert!(
                found.contains(&UNNAMED_SNAPSHOT.to_string()),
                "{call}: {found:?}"
            );
            assert!(
                found.contains(&SNAPSHOT_MATCHER.to_string()),
                "{call}: {found:?}"
            );
        }
        for call in [
            "expect(page).toHaveScreenshot(\"home.png\")",
            "expect(page).toHaveScreenshot([\"dir\", \"home.png\"])",
            "expect(box).toMatchScreenshot(`card`)",
        ] {
            let found = kinds("pkg/test/a.test.ts", &format!("{call};\n"));
            assert!(
                !found.contains(&UNNAMED_SNAPSHOT.to_string()),
                "{call}: {found:?}"
            );
        }
    }

    #[test]
    fn read_inputs_collector_records_image_snapshots_and_type_checkers() {
        let image = kinds(
            "pkg/test/a.test.ts",
            "expect(a).toMatchImageSnapshot({ customSnapshotIdentifier: () => id });\n",
        );
        assert!(image.contains(&IMAGE_SNAPSHOT.to_string()), "{image:?}");
        assert!(
            image.contains(&IMAGE_SNAPSHOT_ANY_NAME.to_string()),
            "{image:?}"
        );
        let literal = kinds(
            "pkg/test/a.test.ts",
            "expect(a).toMatchImageSnapshot({ customSnapshotIdentifier: \"hero\" });\n",
        );
        assert!(
            !literal.contains(&IMAGE_SNAPSHOT_ANY_NAME.to_string()),
            "{literal:?}"
        );
        for command in [
            "execSync(\"tsc --noEmit\")",
            "spawn(\"node_modules/.bin/vue-tsc\", [])",
            "execSync(`npx tsgo ${flags}`)",
        ] {
            let found = kinds("pkg/test/a.test.ts", &format!("{command};\n"));
            assert!(
                found.contains(&TYPE_CHECKER.to_string()),
                "{command}: {found:?}"
            );
        }
        let other = kinds("pkg/test/a.test.ts", "execSync(\"echo tscx\");\n");
        assert!(!other.contains(&TYPE_CHECKER.to_string()), "{other:?}");
    }

    #[test]
    fn read_inputs_collector_records_the_snapshot_settings_of_a_config() {
        let output = collect_output(
            "pkg/playwright.config.ts",
            "export default { snapshotPathTemplate: \"{testDir}/{arg}{ext}\", snapshotDir: dir, resolveScreenshotPath: () => \"x\" };\n",
        );
        let entries = output.annotations.get(&SNAPSHOT_CONFIG).unwrap_or_default();
        for expected in [
            "template={testDir}/{arg}{ext}",
            "snapshot_dir_dynamic",
            "resolver",
        ] {
            assert!(entries.contains(&expected.to_string()), "{entries:?}");
        }
    }

    #[test]
    fn read_inputs_collector_records_joined_and_url_literals() {
        let (literals, scans) = collect(
            "pkg/test/a.test.ts",
            "import { readFileSync } from \"node:fs\";\nconst a = join(process.cwd(), \"src\", \"x\");\nreadFileSync(new URL(\"../MARKS.md\", import.meta.url));\n",
        );
        assert!(literals.contains(&"src/x".to_string()), "{literals:?}");
        assert!(
            literals.contains(&"../MARKS.md".to_string()),
            "{literals:?}"
        );
        assert!(!scans);
    }

    #[test]
    fn read_inputs_collector_gives_the_bare_path_of_an_input_call_a_trailing_slash() {
        let (literals, scans) = collect(
            "packages/app/test/a.test.ts",
            "import { readdirSync } from \"node:fs\";\nconst a = \"docs\";\nreaddirSync(join(process.cwd(), \"src\"));\nreaddirSync(\"lib/x\");\n",
        );
        assert!(literals.contains(&"src/".to_string()));
        assert!(literals.contains(&"src".to_string()));
        assert!(!literals.contains(&"docs/".to_string()));
        assert!(!literals.contains(&"lib/x/".to_string()));
        assert!(!scans);
    }

    fn path_arguments(path: &str, source: &str) -> Vec<String> {
        collect_output(path, source)
            .annotations
            .get(&TEST_PATH_ARGUMENT_LITERALS)
            .unwrap_or_default()
    }

    #[test]
    fn read_inputs_collector_records_the_path_argument_of_an_input_call() {
        let arguments = path_arguments(
            "pkg/test/a.test.ts",
            "import { readdirSync } from \"node:fs\";\nconst a = \"./\";\nreaddirSync(\"./fixtures\");\nreaddirSync(new URL(\"../\", import.meta.url));\nreaddirSync(\"data\");\n",
        );
        assert_eq!(arguments, vec!["../", "./fixtures", "data/"]);
    }

    #[test]
    fn read_inputs_collector_gives_a_child_process_test_path_argument_literals() {
        for import in [
            "import { execFile } from \"node:child_process\";",
            "import { spawn } from \"child_process\";",
            "const { execFile } = require(\"node:child_process\");",
            "const cp = require(\"child_process\");",
            "import \"child_process\";",
        ] {
            let source = format!(
                "{import}\nconst root = new URL(\"../..\", import.meta.url);\nconst a = \"docs\";\n"
            );
            let output = collect_output("pkg/test/a/b.test.ts", &source);
            let arguments = output
                .annotations
                .get(&TEST_PATH_ARGUMENT_LITERALS)
                .unwrap_or_default();
            let literals = output
                .annotations
                .get(&TEST_INPUT_LITERALS)
                .unwrap_or_default();
            assert_eq!(arguments, literals, "{import}");
            assert!(arguments.contains(&"../..".to_string()), "{import}");
            assert!(arguments.contains(&"docs".to_string()), "{import}");
            assert!(!arguments.contains(&"docs/".to_string()), "{import}");
        }
    }

    #[test]
    fn read_inputs_collector_gives_no_path_argument_to_a_test_without_a_child_process_import() {
        for import in [
            "import type { ExecFileOptions } from \"node:child_process\";",
            "import { execFile } from \"./child_process\";",
            "const cp = require(\"./child_process\");",
        ] {
            let source = format!("{import}\nconst root = new URL(\"../..\", import.meta.url);\n");
            let arguments = path_arguments("pkg/test/a/b.test.ts", &source);
            assert!(arguments.is_empty(), "{import}: {arguments:?}");
        }
    }

    #[test]
    fn read_inputs_collector_records_no_path_argument_for_a_plain_literal() {
        let arguments = path_arguments(
            "pkg/test/a.test.ts",
            "import { readdirSync } from \"node:fs\";\nconst a = \"./\";\nreaddirSync(directory);\nconst b = new URL(\"../\", import.meta.url);\n",
        );
        assert!(arguments.is_empty(), "{arguments:?}");
    }

    #[test]
    fn read_inputs_collector_marks_a_non_literal_scan() {
        let (_, scans) = collect(
            "pkg/test/a.test.ts",
            "import { readdirSync } from \"node:fs\";\nreaddirSync(directory);\n",
        );
        assert!(scans);
    }

    #[test]
    fn read_inputs_collector_skips_a_helper_in_a_nested_test_directory() {
        let (_, scans) = collect(
            "pkg/test/bundle/client.ts",
            "import { readdirSync } from \"node:fs\";\nreaddirSync(DIST);\n",
        );
        assert!(!scans);
    }

    #[test]
    fn read_inputs_collector_keeps_the_literals_of_a_helper() {
        let (literals, scans) = collect(
            "pkg/test/support/files.ts",
            "import { readFileSync } from \"node:fs\";\nreadFileSync(\"fixtures/a.txt\");\n",
        );
        assert!(!scans);
        assert!(
            literals.contains(&"fixtures/a.txt".to_string()),
            "{literals:?}"
        );
    }

    #[test]
    fn read_inputs_collector_records_no_literal_for_a_module_specifier() {
        for specifier in [
            "import { a } from \"./x\";",
            "import \"./x\";",
            "import type { A } from \"./x\";",
            "export { a } from \"./x\";",
            "export * from \"./x\";",
            "export * as ns from \"./x\";",
            "const m = import(\"./x\");",
            "const m = import(`./x`);",
            "const m = require(\"./x\");",
            "import x = require(\"./x\");",
            "type T = import(\"./x\").T;",
        ] {
            let source = format!("{specifier}\nconst plain = \"./plain\";\n");
            let (literals, _) = collect("pkg/test/a.test.ts", &source);
            assert_eq!(literals, vec!["./plain".to_string()], "{specifier}");
        }
    }

    #[test]
    fn read_inputs_collector_keeps_a_literal_that_is_not_a_module_specifier() {
        let (literals, _) = collect(
            "pkg/test/a.test.ts",
            "import { a } from \"./x\";\nvi.mock(\"./y\");\nrequire.resolve(\"./z\");\nrequire(name, \"./w\");\nimport(\"./v\", { with: { type: \"json\" } });\n",
        );
        for kept in ["./y", "./z", "./w", "json"] {
            assert!(literals.contains(&kept.to_string()), "{kept}: {literals:?}");
        }
        assert!(!literals.contains(&"./x".to_string()), "{literals:?}");
        assert!(!literals.contains(&"./v".to_string()), "{literals:?}");
    }

    #[test]
    fn read_inputs_collector_marks_a_spec_file_outside_a_test_directory() {
        let (_, scans) = collect(
            "pkg/src/a.spec.ts",
            "import { readdirSync } from \"node:fs\";\nreaddirSync(directory);\n",
        );
        assert!(scans);
    }

    #[test]
    fn read_inputs_collector_skips_a_source_file() {
        let (literals, scans) = collect(
            "pkg/src/a.ts",
            "import { readdirSync } from \"node:fs\";\nreaddirSync(directory, \"x\");\n",
        );
        assert!(literals.is_empty());
        assert!(!scans);
    }

    fn scans(source: &str) -> bool {
        collect("pkg/test/a.test.ts", source).1
    }

    fn assert_all_scan(cases: &[(&str, &str)]) {
        for (label, source) in cases {
            assert!(scans(source), "{label}: {source}");
        }
    }

    fn assert_none_scan(cases: &[(&str, &str)]) {
        for (label, source) in cases {
            assert!(!scans(source), "{label}: {source}");
        }
    }

    #[test]
    fn read_inputs_collector_skips_http_create_server() {
        assert_none_scan(&[
            (
                "named import",
                "import { createServer } from \"node:http\";\nconst server = createServer(handler);\n",
            ),
            (
                "default import",
                "import http from \"node:http\";\nconst server = http.createServer(handler);\n",
            ),
            (
                "namespace import",
                "import * as http from \"http\";\nconst server = http.createServer(handler);\n",
            ),
            (
                "require",
                "const { createServer } = require(\"node:http\");\ncreateServer(handler);\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_skips_a_local_function_named_build() {
        assert_none_scan(&[
            (
                "function declaration",
                "function build(options) { return options; }\nbuild(options);\n",
            ),
            (
                "arrow function",
                "const build = (options) => options;\nbuild(options);\n",
            ),
            (
                "method of an object",
                "const builder = { build() {} };\nbuilder.build(options);\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_skips_a_scan_name_from_another_module() {
        assert_none_scan(&[
            (
                "relative module",
                "import { readdirSync } from \"./helpers\";\nreaddirSync(directory);\n",
            ),
            (
                "package that is no fs or bundler module",
                "import { readFile } from \"lodash\";\nreadFile(file);\n",
            ),
            ("no binding", "readdirSync(directory);\nreadFile(file);\n"),
        ]);
    }

    #[test]
    fn read_inputs_collector_marks_vite_build() {
        assert_all_scan(&[
            (
                "named import",
                "import { build } from \"vite\";\nawait build({ write: false });\n",
            ),
            (
                "aliased import",
                "import { build as bundle } from \"vite\";\nawait bundle({ write: false });\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_marks_node_fs_reads() {
        assert_all_scan(&[
            (
                "node:fs named",
                "import { readdirSync } from \"node:fs\";\nreaddirSync(directory);\n",
            ),
            (
                "fs named",
                "import { readdirSync } from \"fs\";\nreaddirSync(directory);\n",
            ),
            (
                "default",
                "import fs from \"node:fs\";\nfs.readdirSync(directory);\n",
            ),
            (
                "namespace",
                "import * as fs from \"fs\";\nfs.readFileSync(file);\n",
            ),
            (
                "require destructured",
                "const { readdirSync } = require(\"fs\");\nreaddirSync(directory);\n",
            ),
            (
                "require namespace",
                "const fs = require(\"node:fs\");\nfs.readdirSync(directory);\n",
            ),
            (
                "require member",
                "require(\"fs\").readdirSync(directory);\n",
            ),
            (
                "aliased import",
                "import { readFileSync as read } from \"fs\";\nread(file);\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_marks_fs_promises() {
        assert_all_scan(&[
            (
                "node:fs/promises named",
                "import { readdir } from \"node:fs/promises\";\nawait readdir(directory);\n",
            ),
            (
                "fs/promises default",
                "import fsp from \"fs/promises\";\nawait fsp.readFile(file);\n",
            ),
            (
                "fs/promises namespace",
                "import * as fsp from \"fs/promises\";\nawait fsp.readdir(directory);\n",
            ),
            (
                "promises member of node:fs",
                "import fs from \"node:fs\";\nawait fs.promises.readdir(directory);\n",
            ),
            (
                "promises import of node:fs",
                "import { promises as fsp } from \"node:fs\";\nawait fsp.readFile(file);\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_marks_glob_packages() {
        assert_all_scan(&[
            (
                "fast-glob default",
                "import fg from \"fast-glob\";\nawait fg(pattern);\n",
            ),
            (
                "fast-glob sync",
                "import fg from \"fast-glob\";\nfg.sync(pattern);\n",
            ),
            (
                "tinyglobby",
                "import { glob } from \"tinyglobby\";\nawait glob(pattern);\n",
            ),
            (
                "globby",
                "import { globby } from \"globby\";\nawait globby(pattern);\n",
            ),
            (
                "glob",
                "import { globSync } from \"glob\";\nglobSync(pattern);\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_marks_bundlers() {
        assert_all_scan(&[
            (
                "rollup",
                "import { rollup } from \"rollup\";\nawait rollup({ input });\n",
            ),
            (
                "esbuild named",
                "import { build } from \"esbuild\";\nawait build({ entryPoints });\n",
            ),
            (
                "esbuild namespace",
                "import * as esbuild from \"esbuild\";\nawait esbuild.build({ entryPoints });\n",
            ),
            (
                "webpack",
                "import webpack from \"webpack\";\nwebpack(config, callback);\n",
            ),
            (
                "tsdown named",
                "import { build } from \"tsdown\";\nawait build({ entry });\n",
            ),
        ]);
    }

    #[test]
    fn read_inputs_collector_skips_an_imported_call_with_a_literal_path() {
        let (literals, scans) = collect(
            "pkg/test/a.test.ts",
            "import { readFileSync } from \"node:fs\";\nreadFileSync(\"fixtures/a.txt\");\n",
        );
        assert!(!scans);
        assert!(
            literals.contains(&"fixtures/a.txt".to_string()),
            "{literals:?}"
        );
    }

    #[allow(clippy::disallowed_methods)]
    fn collect_module_literals(path: &str, source: &str) -> (Vec<String>, Vec<String>) {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, source, SourceType::ts()).parse();
        let path = RootRelativePath::from_forward_slash(path);
        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &parsed.program,
                is_tsx: false,
            },
            source,
            path: &path,
            file_id: FileId::new(InternId(0)),
            imports: &[],
        };
        let output = ReadInputsCollector::new().collect(
            &ctx,
            &mut Interner::new(),
            &mut DiagnosticBag::new(),
        );
        (
            output
                .annotations
                .get(&MODULE_ANCHORED_LITERALS)
                .unwrap_or_default(),
            output
                .annotations
                .get(&MODULE_UNANCHORED_LITERALS)
                .unwrap_or_default(),
        )
    }

    #[test]
    fn read_inputs_collector_anchors_a_join_on_the_module_location() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/infra/migrations.ts",
            "import path from \"node:path\";\nconst a = path.join(import.meta.dirname, \"..\", \"..\", \"db\", \"migrations\");\nconst b = path.resolve(__dirname, \"data\", \"x.json\");\n",
        );
        assert_eq!(anchored, ["../../db/migrations", "data/x.json"]);
        assert!(unanchored.is_empty(), "{unanchored:?}");
    }

    #[test]
    fn read_inputs_collector_anchors_a_url_on_import_meta_url() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "const a = new URL(\"../data/x.json\", import.meta.url);\nconst b = new URL(\"../other\", base);\nconst c = new URL(\"https://example.invalid/a\");\n",
        );
        assert_eq!(anchored, ["../data/x.json"]);
        assert!(unanchored.is_empty(), "{unanchored:?}");
    }

    #[test]
    fn read_inputs_collector_leaves_a_join_on_an_unknown_base_unanchored() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/service/paths.ts",
            "import { join as joinPath } from \"path\";\nconst root = joinPath(import.meta.dirname, \"..\");\nexport const recipes = joinPath(root, \"..\", \"presets\", \"recipes\");\n",
        );
        assert_eq!(anchored, [".."]);
        assert_eq!(unanchored, ["../presets/recipes"]);
    }

    #[test]
    fn read_inputs_collector_binds_a_required_path_module() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.js",
            "const { join } = require(\"node:path\");\nconst path = require(\"path\");\njoin(__dirname, \"a\");\npath.join(base, \"b\", \"c\");\n",
        );
        assert_eq!(anchored, ["a"]);
        assert_eq!(unanchored, ["b/c"]);
    }

    #[test]
    fn read_inputs_collector_skips_a_join_that_is_not_bound_to_the_path_module() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "import { join } from \"./helpers\";\nimport url from \"node:url\";\njoin(import.meta.dirname, \"a\");\nurl.join(base, \"b\");\nlocal.join(base, \"c\");\n",
        );
        assert!(anchored.is_empty(), "{anchored:?}");
        assert!(unanchored.is_empty(), "{unanchored:?}");
    }

    #[test]
    fn read_inputs_collector_skips_the_plain_string_literals_of_a_module() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "import { join } from \"node:path\";\nconst kind = \"presets/recipes\";\nconst tpl = `data/x.json`;\njoin(base);\njoin(base, name);\n",
        );
        assert!(anchored.is_empty(), "{anchored:?}");
        assert!(unanchored.is_empty(), "{unanchored:?}");
    }

    #[test]
    fn read_inputs_collector_records_the_compiled_script_of_a_worker() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "new Worker(\"./w.js\");\nnew threads.SharedWorker(\"../x.mjs\");\nnew Worker(\"./w.json\");\nnew Worker(name);\nnew Other(\"./o.js\");\n",
        );
        assert!(anchored.is_empty(), "{anchored:?}");
        assert_eq!(unanchored, ["../x.mjs", "./w.js"]);
    }

    #[test]
    fn read_inputs_collector_records_the_compiled_script_of_a_child_process() {
        let (_, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "import cp from \"node:child_process\";\ncp.fork(\"./a.js\");\ncp.spawn(\"node\", [\"--flag\", \"./b.cjs\"]);\ncp.execFile(process.execPath, [`./c.mjs`]);\ncp.exec(\"./d.js\");\ncp.fork(\"./e.json\");\n",
        );
        assert_eq!(unanchored, ["./a.js", "./b.cjs", "./c.mjs"]);
    }

    #[test]
    fn read_inputs_collector_skips_a_process_call_of_a_module_without_child_process() {
        let (anchored, unanchored) = collect_module_literals(
            "pkg/src/a.ts",
            "function fork(path: string) { return path; }\nfork(\"./a.js\");\nspawn(\"node\", [\"./b.js\"]);\n",
        );
        assert!(anchored.is_empty(), "{anchored:?}");
        assert!(unanchored.is_empty(), "{unanchored:?}");
    }

    #[test]
    fn read_inputs_collector_keeps_the_test_rules_for_a_test_file() {
        let (literals, _) = collect(
            "pkg/test/a.test.ts",
            "const kind = \"presets/recipes\";\njoin(base, \"a\", \"b\");\n",
        );
        assert!(literals.contains(&"presets/recipes".to_string()));
        assert!(literals.contains(&"a/b".to_string()));
        let (anchored, unanchored) = collect_module_literals(
            "pkg/test/a.test.ts",
            "import { join } from \"node:path\";\njoin(import.meta.dirname, \"a\");\n",
        );
        assert!(anchored.is_empty() && unanchored.is_empty());
    }
}
