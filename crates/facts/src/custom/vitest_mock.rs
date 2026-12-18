//! `VitestMockCollector` — detects Vitest mock/unmock/importActual/importMock patterns.
//!
//! Visits each node of the oxc AST to find `vi.mock`, `vi.doMock`, `vi.unmock`,
//! `vi.doUnmock`, `vi.importActual`, and `vi.importMock` calls. Each call with
//! a literal path gives a dependency edge from the test file to the target.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use oxc_ast::ast::{
    Argument, CallExpression, Expression, FormalParameters, FunctionBody, ImportExpression,
    Program, Statement,
};
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use serde::{Deserialize, Serialize};
use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::non_literal::{
    literal_specifier, NonLiteralSpecifier, NON_LITERAL_VITEST_MOCKS,
};
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

pub const VITEST_MOCK_SITES: AnnotationKey<VitestMockSites> =
    AnnotationKey::new("vitest_mock_sites", TypeTag::VitestMockSites);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VitestMockSites {
    pub factory_mocks: Vec<String>,
    pub factory_do_mocks: Vec<FactoryDoMock>,
    pub automocks: Vec<String>,
    pub loads_original: Vec<String>,
    pub static_imports: Vec<String>,
    pub dynamic_imports: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryDoMock {
    pub specifier: String,
    pub earlier_dynamic_imports: Vec<String>,
}

impl VitestMockSites {
    fn has_mock(&self) -> bool {
        !(self.factory_mocks.is_empty()
            && self.factory_do_mocks.is_empty()
            && self.automocks.is_empty())
    }
}

/// Detects Vitest mock-related calls and produces import actions.
///
/// Each of the six Vitest mock APIs names a module that the test depends on:
/// a factory replaces only the exports that it lists, an automock reads the
/// real module, and a change of the target can change the test result. Each
/// call with a literal path gives `ImportAction::Add`. No call removes an edge.
///
/// A path that is not a string literal is recorded under
/// [`NON_LITERAL_VITEST_MOCKS`], which gives an unresolved-import diagnostic.
#[derive(Debug)]
pub struct VitestMockCollector;

impl VitestMockCollector {
    /// Creates a new `VitestMockCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for VitestMockCollector {
    /// Returns a new `VitestMockCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

const VITEST_MODULE_CALLS: [&str; 6] = [
    "mock",
    "doMock",
    "unmock",
    "doUnmock",
    "importActual",
    "importMock",
];

impl FactCollector for VitestMockCollector {
    fn name(&self) -> &str {
        "VitestMock"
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

    /// Visits the full AST and returns one `ImportAction::Add` per literal path.
    ///
    /// Returns `CollectorOutput::default()` for non-TypeScript AST contexts.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return CollectorOutput::default();
        };

        let mut visitor = VitestCallVisitor {
            source: ctx.source,
            top_level_calls: top_level_calls(program),
            literal: Vec::new(),
            non_literal: Vec::new(),
            factory_mocks: BTreeSet::new(),
            factory_do_mocks: BTreeMap::new(),
            automocks: BTreeSet::new(),
            loads_original: BTreeSet::new(),
            dynamic_imports: Vec::new(),
        };
        visitor.visit_program(program);

        let mut output = CollectorOutput::default();
        for (path, span) in &visitor.literal {
            output.import_actions.insert(
                ModuleSpecifier::new(interner.intern(path)),
                ImportAction::Add { span: *span },
            );
        }
        if !visitor.non_literal.is_empty() {
            output
                .annotations
                .set(&NON_LITERAL_VITEST_MOCKS, &visitor.non_literal);
        }
        let static_imports: BTreeSet<String> = ctx
            .imports
            .iter()
            .filter(|import| !import.is_dynamic && !import.is_type_only)
            .map(|import| interner.resolve(import.specifier.0).to_string())
            .collect();
        let sites = visitor.into_sites(static_imports);
        if sites.has_mock() {
            output.annotations.set(&VITEST_MOCK_SITES, &sites);
        }
        output
    }
}

struct VitestCallVisitor<'s> {
    source: &'s str,
    top_level_calls: HashSet<u32>,
    literal: Vec<(String, Span)>,
    non_literal: Vec<NonLiteralSpecifier>,
    factory_mocks: BTreeSet<String>,
    factory_do_mocks: BTreeMap<String, u32>,
    automocks: BTreeSet<String>,
    loads_original: BTreeSet<String>,
    dynamic_imports: Vec<(String, u32)>,
}

impl VitestCallVisitor<'_> {
    fn into_sites(self, static_imports: BTreeSet<String>) -> VitestMockSites {
        let dynamic_imports = self.dynamic_imports;
        let factory_do_mocks = self
            .factory_do_mocks
            .into_iter()
            .map(|(specifier, first_call)| FactoryDoMock {
                specifier,
                earlier_dynamic_imports: sorted(
                    dynamic_imports
                        .iter()
                        .filter(|(_, start)| *start < first_call)
                        .map(|(path, _)| path.clone()),
                ),
            })
            .collect();
        VitestMockSites {
            factory_mocks: self.factory_mocks.into_iter().collect(),
            factory_do_mocks,
            automocks: self.automocks.into_iter().collect(),
            loads_original: self.loads_original.into_iter().collect(),
            static_imports: static_imports.into_iter().collect(),
            dynamic_imports: sorted(dynamic_imports.iter().map(|(path, _)| path.clone())),
        }
    }

    fn record_mock(&mut self, name: &str, call: &CallExpression<'_>, path: &str) {
        let direct = call
            .arguments
            .first()
            .and_then(Argument::as_expression)
            .and_then(literal_specifier)
            .is_some();
        if call.arguments.len() == 1 {
            self.automocks.insert(path.to_string());
        }
        let factory = match call.arguments.as_slice() {
            [_, factory] if direct => parameterless_factory(factory),
            _ => None,
        };
        let scan = factory.map(|body| FactoryScan::of(body, path));
        let in_position = name == "doMock" || self.top_level_calls.contains(&call.span.start);
        match scan {
            Some(scan) if in_position && !scan.loads_original => {
                self.loads_original.extend(scan.imports);
                if name == "doMock" {
                    let first_call = self
                        .factory_do_mocks
                        .entry(path.to_string())
                        .or_insert(call.span.start);
                    *first_call = (*first_call).min(call.span.start);
                } else {
                    self.factory_mocks.insert(path.to_string());
                }
            }
            _ => {
                self.loads_original.insert(path.to_string());
            }
        }
    }
}

fn sorted(paths: impl Iterator<Item = String>) -> Vec<String> {
    paths.collect::<BTreeSet<String>>().into_iter().collect()
}

fn top_level_calls(program: &Program<'_>) -> HashSet<u32> {
    program
        .body
        .iter()
        .filter_map(|statement| match statement {
            Statement::ExpressionStatement(statement) => {
                match statement.expression.get_inner_expression() {
                    Expression::CallExpression(call) => Some(call.span.start),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

fn parameterless_factory<'a, 'b>(argument: &'b Argument<'a>) -> Option<&'b FunctionBody<'a>> {
    let (params, body): (&FormalParameters<'a>, &FunctionBody<'a>) = match argument
        .as_expression()?
        .get_inner_expression()
    {
        Expression::ArrowFunctionExpression(arrow) => (&arrow.params, &arrow.body),
        Expression::FunctionExpression(function) => (&function.params, function.body.as_deref()?),
        _ => return None,
    };
    (params.items.is_empty() && params.rest.is_none()).then_some(body)
}

struct FactoryScan<'p> {
    path: &'p str,
    loads_original: bool,
    imports: Vec<String>,
}

impl<'p> FactoryScan<'p> {
    fn of(body: &FunctionBody<'_>, path: &'p str) -> Self {
        let mut scan = Self {
            path,
            loads_original: false,
            imports: Vec::new(),
        };
        scan.visit_function_body(body);
        scan
    }

    fn record(&mut self, path: Option<&str>) {
        match path {
            Some(path) if path != self.path => self.imports.push(path.to_string()),
            _ => self.loads_original = true,
        }
    }
}

impl<'a> Visit<'a> for FactoryScan<'_> {
    fn visit_import_expression(&mut self, import: &ImportExpression<'a>) {
        self.record(literal_specifier(&import.source));
        walk::walk_import_expression(self, import);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let (Some("importActual" | "importMock"), Some(argument)) =
            (vitest_module_call(call), call.arguments.first())
        {
            self.record(literal_path(argument));
        }
        walk::walk_call_expression(self, call);
    }
}

fn vitest_module_call(call: &CallExpression<'_>) -> Option<&'static str> {
    let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression() else {
        return None;
    };
    let Expression::Identifier(object) = member.object.get_inner_expression() else {
        return None;
    };
    if object.name.as_str() != "vi" {
        return None;
    }
    VITEST_MODULE_CALLS
        .into_iter()
        .find(|name| *name == member.property.name.as_str())
}

fn literal_path<'a>(argument: &'a Argument<'_>) -> Option<&'a str> {
    let expression = argument.as_expression()?;
    match expression.get_inner_expression() {
        Expression::ImportExpression(import) => literal_specifier(&import.source),
        expression => literal_specifier(expression),
    }
}

impl<'a> Visit<'a> for VitestCallVisitor<'_> {
    fn visit_import_expression(&mut self, import: &ImportExpression<'a>) {
        if let Some(path) = literal_specifier(&import.source) {
            self.dynamic_imports
                .push((path.to_string(), import.span.start));
        }
        walk::walk_import_expression(self, import);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let (Some(name), Some(argument)) = (vitest_module_call(call), call.arguments.first()) {
            let span = Span {
                start: call.span.start,
                end: call.span.end,
            };
            match literal_path(argument) {
                Some(path) => {
                    self.literal.push((path.to_string(), span));
                    match name {
                        "mock" | "doMock" => self.record_mock(name, call, path),
                        _ => {
                            self.loads_original.insert(path.to_string());
                        }
                    }
                }
                None => self.non_literal.push(NonLiteralSpecifier::at(
                    self.source,
                    span,
                    &format!("vi.{name}"),
                    argument.span(),
                )),
            }
        }
        walk::walk_call_expression(self, call);
    }
}
