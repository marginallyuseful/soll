//! Python source parser using tree-sitter-python.
//!
//! Extracts every import and every site where a file reaches code or data that
//! static analysis cannot follow. Unanalysable sites are recorded, never skipped.

mod analysis;
mod calls;
mod commands;
mod derivation;
mod extract;
mod fixtures;
mod helper_bodies;
mod helpers;
mod imports;
mod literals;
mod loops;
mod objects;
mod paths;
mod resources;
mod syntax;
mod values;
mod writes;

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::Language;
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::path::RootRelativePath;
use soll_core::{Annotations, DiagnosticBag, FileId, Interner};
use tree_sitter::Node;

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ParsedFile};

use analysis::Analysis;
use syntax::{named_children, text};

static PYTHON_LANGUAGES: &[Language] = &[Language::Python];

/// A dotted string passed to `mock.patch` or `monkeypatch.setattr`, with the byte span of its argument.
///
/// The target names a module that runs without an import statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonStringTarget {
    pub target: String,
    pub start: u32,
    pub end: u32,
}

impl soll_core::annotations::OrderedPayload for PythonStringTarget {}

/// A string with its byte span that a later step matches against the file index.
///
/// Each Python file records the literals that look like a module name or a path. The parser does not resolve them.
/// The key `python.programs` reuses this record for the literal words of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonTestLiteral {
    pub value: String,
    pub start: u32,
    pub end: u32,
}

impl soll_core::annotations::OrderedPayload for PythonTestLiteral {}

/// The module of an import record with the byte span of the call or statement that made the record.
///
/// `module` and the span match the specifier and the span of that record, so a reader can pair them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonModuleMark {
    pub module: String,
    pub start: u32,
    pub end: u32,
}

impl soll_core::annotations::OrderedPayload for PythonModuleMark {}

/// The call that reads a repository path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PythonPathKind {
    FileRead,
    Subprocess,
    SpecFromFileLocation,
    Runpy,
    SysPathInsert,
}

/// The base of a path reference: the directory of the file, the working directory or the file of an imported module.
///
/// `ModuleFile` has the dotted module name. Its path is relative to that file: `.` is the file and `..` is its directory.
/// `ImportedNameFile` has the dotted name that `from a import name` binds, as `a.name`.
/// The name can be an attribute of `a` that refers to another module, so the file is only a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PythonPathAnchor {
    FileDir,
    Cwd,
    ModuleFile(String),
    ImportedNameFile(String),
}

/// A repository path that the parser evaluated statically, normalised and relative to its anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonPathRef {
    pub kind: PythonPathKind,
    pub anchor: PythonPathAnchor,
    pub path: String,
    pub start: u32,
    pub end: u32,
}

impl soll_core::annotations::OrderedPayload for PythonPathRef {}

/// The kind of code that static analysis cannot follow.
///
/// `ComputedMainModule` is the module name of `python -m X` or `runpy.run_module(X)` that the parser cannot evaluate.
/// The class bounds X. A later step adds `X/__main__.py` for each module that X can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PythonSiteKind {
    ComputedImport,
    ComputedTarget,
    ComputedPath,
    ExecOrEval,
    ModuleScan,
    SysPathEdit,
    SysModulesWrite,
    ReaderUnresolved,
    SubprocessUnresolved,
    ComputedMainModule,
}

/// What limits the set of modules or paths that a site can reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PythonBound {
    Prefix(String),
    Anchor(String),
    Table(Vec<String>),
}

/// Returns true when the file name of `path` is `conftest.py`, `test_*.py` or `*_test.py`.
/// pytest collects these names by default, so facts, graph and fixtures share one rule.
pub fn is_named_test_module(path: &str) -> bool {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    file_name == "conftest.py"
        || (file_name.starts_with("test_") && file_name.ends_with(".py"))
        || file_name.ends_with("_test.py")
}

/// The constant directory in front of a path that a parameter completes, evaluated like a [`PythonPathRef`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonPathBase {
    pub anchor: PythonPathAnchor,
    pub path: String,
}

/// How far a site reaches: a known bound, a function parameter, or anything.
///
/// `prefix` is the constant directory that the path starts with: `os.path.join(FIXTURES, name)` has `FIXTURES`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PythonSiteClass {
    Bounded(PythonBound),
    Param {
        function: String,
        parameter: String,
        prefix: Option<PythonPathBase>,
    },
    Unbounded,
    FixtureParam {
        function: String,
        parameter: String,
    },
}

/// The value that one fixture definition gives, as stored in [`PYTHON_FIXTURES`].
///
/// `Parameter` names a parameter of the fixture that pytest fills with the fixture of that name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PythonFixtureValue {
    Temporary,
    Parameter(String),
    Other,
}

const FIXTURE_PARAMETER_PREFIX: &str = "parameter:";

impl PythonFixtureValue {
    pub fn encode(&self) -> String {
        match self {
            PythonFixtureValue::Temporary => "temporary".to_string(),
            PythonFixtureValue::Parameter(name) => format!("{FIXTURE_PARAMETER_PREFIX}{name}"),
            PythonFixtureValue::Other => "other".to_string(),
        }
    }

    pub fn decode(encoded: &str) -> Self {
        match encoded.strip_prefix(FIXTURE_PARAMETER_PREFIX) {
            Some(name) => PythonFixtureValue::Parameter(name.to_string()),
            None if encoded == "temporary" => PythonFixtureValue::Temporary,
            None => PythonFixtureValue::Other,
        }
    }
}

/// One unanalysable site with its span and 1-based line and column.
///
/// `class` is set for computed imports and for unresolved reads, paths and subprocess calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonSite {
    pub kind: PythonSiteKind,
    pub class: Option<PythonSiteClass>,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
}

impl soll_core::annotations::OrderedPayload for PythonSite {}

/// Annotation key for the string targets of mock and monkeypatch calls.
pub const PYTHON_STRING_TARGETS: AnnotationKey<Vec<PythonStringTarget>> =
    AnnotationKey::new("python.string_targets", TypeTag::VecPythonStringTarget);

/// Annotation key for the module and path literals of a Python file. Absent when the file has none.
pub const PYTHON_TEST_LITERALS: AnnotationKey<Vec<PythonTestLiteral>> =
    AnnotationKey::new("python.test_literals", TypeTag::VecPythonTestLiteral);

/// Annotation key for the records of `python -m X` and `runpy.run_module(X)`. These also run `X/__main__.py`.
pub const PYTHON_MAIN_MODULES: AnnotationKey<Vec<PythonModuleMark>> =
    AnnotationKey::new("python.main_modules", TypeTag::VecPythonModuleMark);

/// Annotation key for the records of a module-level `pytest_plugins` assignment. pytest loads them for the whole session.
pub const PYTHON_SESSION_PLUGINS: AnnotationKey<Vec<PythonModuleMark>> =
    AnnotationKey::new("python.session_plugins", TypeTag::VecPythonModuleMark);

/// Annotation key for the literal words of the commands that run no Python interpreter. Absent when the file has none.
///
/// Each word that is no option has one record with the span of the call. `uv run tool` has `tool` too,
/// so a later step can match the words against the console scripts of the repository.
pub const PYTHON_PROGRAMS: AnnotationKey<Vec<PythonTestLiteral>> =
    AnnotationKey::new("python.programs", TypeTag::VecPythonTestLiteral);

/// Annotation key for the statically evaluated repository paths.
pub const PYTHON_PATH_REFS: AnnotationKey<Vec<PythonPathRef>> =
    AnnotationKey::new("python.path_refs", TypeTag::VecPythonPathRef);

/// Annotation key for the unanalysable sites. Absent when the file has none.
pub const PYTHON_SITES: AnnotationKey<Vec<PythonSite>> =
    AnnotationKey::new("python.sites", TypeTag::VecPythonSite);

/// Annotation key for the body spans of the functions that pytest calls after it imports the file.
///
/// A record has the function name and the span of the body. The functions are the module-level `test_*`
/// functions and the `test_*` methods of the module-level `Test*` classes. No import-time code reaches them. Absent when the file has none.
pub const PYTHON_TEST_BODIES: AnnotationKey<Vec<PythonTestLiteral>> =
    AnnotationKey::new("python.test_bodies", TypeTag::VecPythonTestLiteral);

/// Annotation key for the body spans of the helper functions that run only after pytest imports the file.
/// A record has the function name and the span of the body. No import-time code references the helper, directly or through other helpers.
/// Methods of a non-test class are helpers of the class. Absent when the file has none.
pub const PYTHON_HELPER_BODIES: AnnotationKey<Vec<PythonTestLiteral>> =
    AnnotationKey::new("python.helper_bodies", TypeTag::VecPythonTestLiteral);

/// Annotation key for the module-level `pytest_*` function names. Absent when the file has none.
pub const PYTHON_HOOKS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.hooks", TypeTag::VecString);

/// Annotation key for the fixture definitions: each fixture name with the encoded [`PythonFixtureValue`] of each definition.
pub const PYTHON_FIXTURES: AnnotationKey<BTreeMap<String, Vec<String>>> =
    AnnotationKey::new("python.fixtures", TypeTag::HashMapStringVecString);

/// Annotation key for the argument names of the parametrize calls and marks. Absent when the file has none.
pub const PYTHON_PARAMETRIZED: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.parametrized", TypeTag::VecString);

/// Annotation key for the built-in temporary names that a function parameter of the file reads as a temporary path.
/// The taint step uses it when the repository binds such a name, because the dropped sites can then read a repository path.
pub const PYTHON_TEMP_PARAM_USES: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.temp_param_uses", TypeTag::VecString);

/// Annotation key set to `true` when a parametrize call or a fixture `name=` argument is computed.
pub const PYTHON_COMPUTED_FIXTURE_NAMES: AnnotationKey<bool> =
    AnnotationKey::new("python.computed_fixture_names", TypeTag::Bool);

/// Annotation key set to `true` when an autouse fixture of the file has the value other.
/// The taint step reads it, because such a fixture can fill a temporary path of each test from the repository.
pub const PYTHON_AUTOUSE_OTHER: AnnotationKey<bool> =
    AnnotationKey::new("python.autouse_other", TypeTag::Bool);

/// Annotation key set to `true` when the module has a top-level `if __name__ == "__main__":` block.
pub const PYTHON_SCRIPT: AnnotationKey<bool> = AnnotationKey::new("python.script", TypeTag::Bool);

/// The built-in Python parser.
///
/// Records imports as [`ImportRecord`] entries and the other findings as typed annotations.
/// A syntax error adds a `ParseError` diagnostic and keeps every record found.
#[derive(Debug)]
pub struct PythonParser;

impl PythonParser {
    /// Creates a new `PythonParser`. The parser is stateless.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PythonParser {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for PythonParser {
    fn languages(&self) -> &[Language] {
        PYTHON_LANGUAGES
    }

    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let mut parsed = ParsedFile {
            file_id,
            imports: Vec::new(),
            exports: Vec::new(),
            annotations: Annotations::new(),
        };
        let mut parser = tree_sitter::Parser::new();
        let tree = parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .ok()
            .and_then(|()| parser.parse(source, None));
        let Some(tree) = tree else {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::ParseError,
                    "tree-sitter could not parse the file",
                )
                .with_file(path.as_str()),
            );
            return parsed;
        };
        let root = tree.root_node();
        let file_name = path.as_str().rsplit('/').next().unwrap_or("");
        let file_stem = file_name.strip_suffix(".py").unwrap_or(file_name);
        let mut extractor = Extractor {
            analysis: Analysis::build(root, source, file_name),
            interner,
            diagnostics,
            path: path.as_str(),
            imports: Vec::new(),
            string_targets: Vec::new(),
            path_refs: Vec::new(),
            main_modules: Vec::new(),
            session_plugins: Vec::new(),
            programs: Vec::new(),
            sites: Vec::new(),
            suppressed: HashSet::new(),
        };
        extractor.run(root);

        let test_literals = literals::test_literals(root, source);
        let hooks = pytest_hooks(root, source);
        let helper_bodies::TestTimeBodies {
            tests: test_bodies,
            helpers: helper_bodies,
        } = helper_bodies::test_time_bodies(
            root,
            source,
            file_stem,
            test_function_bodies(root, source),
        );
        let is_script = has_main_guard(root, source);
        let fixture_facts = extractor.analysis.fixture_facts(root);
        parsed.imports = extractor.imports;
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_STRING_TARGETS,
            extractor.string_targets,
        );
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_PATH_REFS,
            extractor.path_refs,
        );
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_MAIN_MODULES,
            extractor.main_modules,
        );
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_SESSION_PLUGINS,
            extractor.session_plugins,
        );
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_PROGRAMS,
            extractor.programs,
        );
        set_if_not_empty(&mut parsed.annotations, &PYTHON_SITES, extractor.sites);
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_TEST_LITERALS,
            test_literals,
        );
        set_if_not_empty(&mut parsed.annotations, &PYTHON_HOOKS, hooks);
        set_if_not_empty(&mut parsed.annotations, &PYTHON_TEST_BODIES, test_bodies);
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_HELPER_BODIES,
            helper_bodies,
        );
        if is_script {
            parsed.annotations.set(&PYTHON_SCRIPT, &true);
        }
        fixture_facts.annotate(&mut parsed.annotations);
        set_if_not_empty(
            &mut parsed.annotations,
            &PYTHON_TEMP_PARAM_USES,
            extractor.analysis.temp_param_uses(),
        );
        parsed
    }
}

struct Extractor<'a, 't> {
    analysis: Analysis<'t>,
    interner: &'a mut Interner,
    diagnostics: &'a mut DiagnosticBag,
    path: &'a str,
    imports: Vec<ImportRecord>,
    string_targets: Vec<PythonStringTarget>,
    path_refs: Vec<PythonPathRef>,
    main_modules: Vec<PythonModuleMark>,
    session_plugins: Vec<PythonModuleMark>,
    programs: Vec<PythonTestLiteral>,
    sites: Vec<PythonSite>,
    suppressed: HashSet<usize>,
}

fn set_if_not_empty<T: Serialize + soll_core::annotations::OrderedPayload>(
    annotations: &mut Annotations,
    key: &AnnotationKey<Vec<T>>,
    values: Vec<T>,
) {
    if !values.is_empty() {
        annotations.set(key, &values);
    }
}

fn module_level_statements(root: Node<'_>) -> Vec<Node<'_>> {
    let mut statements = Vec::new();
    let mut pending = named_children(root);
    pending.reverse();
    while let Some(statement) = pending.pop() {
        match statement.kind() {
            "if_statement" | "elif_clause" | "else_clause" | "try_statement" | "except_clause"
            | "finally_clause" | "with_statement" | "for_statement" | "while_statement"
            | "block" => {
                let mut children = named_children(statement);
                children.reverse();
                pending.extend(children);
            }
            _ => statements.push(statement),
        }
    }
    statements
}

fn pytest_hooks(root: Node<'_>, source: &str) -> Vec<String> {
    module_level_statements(root)
        .into_iter()
        .filter_map(|statement| match statement.kind() {
            "function_definition" => Some(statement),
            "decorated_definition" => statement.child_by_field_name("definition"),
            _ => None,
        })
        .filter(|definition| definition.kind() == "function_definition")
        .filter_map(|definition| definition.child_by_field_name("name"))
        .map(|name| text(name, source))
        .filter(|name| name.starts_with("pytest_"))
        .map(str::to_string)
        .collect()
}

fn test_function_bodies(root: Node<'_>, source: &str) -> Vec<PythonTestLiteral> {
    if root.has_error() {
        return Vec::new();
    }
    let mut bodies = Vec::new();
    for definition in module_level_statements(root)
        .into_iter()
        .filter_map(definition_of)
    {
        match definition.kind() {
            "function_definition" => bodies.extend(test_function_body(definition, source)),
            "class_definition" => bodies.extend(test_method_bodies(definition, source)),
            _ => {}
        }
    }
    bodies
}

fn definition_of(statement: Node<'_>) -> Option<Node<'_>> {
    match statement.kind() {
        "function_definition" | "class_definition" => Some(statement),
        "decorated_definition" => statement.child_by_field_name("definition"),
        _ => None,
    }
}

fn test_method_bodies(class: Node<'_>, source: &str) -> Vec<PythonTestLiteral> {
    let is_test_class = class
        .child_by_field_name("name")
        .is_some_and(|name| text(name, source).starts_with("Test"));
    let Some(members) = class.child_by_field_name("body").filter(|_| is_test_class) else {
        return Vec::new();
    };
    named_children(members)
        .into_iter()
        .filter_map(definition_of)
        .filter(|member| member.kind() == "function_definition")
        .filter_map(|method| test_function_body(method, source))
        .collect()
}

fn test_function_body(function: Node<'_>, source: &str) -> Option<PythonTestLiteral> {
    let name = text(function.child_by_field_name("name")?, source);
    let body = function.child_by_field_name("body")?;
    name.starts_with("test_").then(|| PythonTestLiteral {
        value: name.to_string(),
        start: body.start_byte() as u32,
        end: body.end_byte() as u32,
    })
}

fn has_main_guard(root: Node<'_>, source: &str) -> bool {
    named_children(root)
        .into_iter()
        .filter(|statement| statement.kind() == "if_statement")
        .filter_map(|statement| statement.child_by_field_name("condition"))
        .any(|condition| is_main_comparison(condition, source))
}

fn is_main_comparison(condition: Node<'_>, source: &str) -> bool {
    if condition.kind() != "comparison_operator" {
        return false;
    }
    let operands = named_children(condition);
    let [left, right] = operands.as_slice() else {
        return false;
    };
    if !text(condition, source).contains("==") {
        return false;
    }
    let is_name =
        |node: &Node<'_>| node.kind() == "identifier" && text(*node, source) == "__name__";
    let is_main = |node: &Node<'_>| {
        node.kind() == "string" && matches!(text(*node, source), "\"__main__\"" | "'__main__'")
    };
    (is_name(left) && is_main(right)) || (is_main(left) && is_name(right))
}
