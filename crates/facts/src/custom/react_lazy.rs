//! `ReactLazyCollector` — detects `import()` expression patterns.
//!
//! Visits each node of the oxc AST to find dynamic `import(specifier)`
//! expressions and records the specifier as an additional dependency edge via
//! `ImportAction::Add`. The visitor is the generated `oxc_ast_visit::Visit`
//! walk, so an `import()` gives an edge in every syntactic position.

use oxc_ast::ast::{Expression, ImportExpression};
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::import_pattern::{package_file_pattern, template_pattern, IMPORT_PATTERNS};
use crate::custom::non_literal::{literal_specifier, NonLiteralSpecifier, NON_LITERAL_IMPORTS};
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects dynamic `import()` expressions and produces dependency edges.
///
/// Any `import(specifier)` expression whose specifier is a string literal, or a
/// template literal without substitutions, is recorded as an `ImportRecord`
/// with `is_dynamic = true` via `ImportAction::Add`. Any other specifier is
/// recorded under [`NON_LITERAL_IMPORTS`], which gives an unresolved-import
/// diagnostic.
#[derive(Debug)]
pub struct ReactLazyCollector;

impl ReactLazyCollector {
    /// Creates a new `ReactLazyCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ReactLazyCollector {
    /// Returns a new `ReactLazyCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for ReactLazyCollector {
    fn name(&self) -> &str {
        "ReactLazy"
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

    /// Visits the entire AST looking for `import(specifier)` expressions.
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

        let mut visitor = ImportVisitor {
            source: ctx.source,
            interner,
            literal: Vec::new(),
            non_literal: Vec::new(),
            patterns: Vec::new(),
        };
        visitor.visit_program(program);
        let ImportVisitor {
            literal,
            non_literal,
            mut patterns,
            ..
        } = visitor;

        let mut output = CollectorOutput::default();
        for (specifier, span) in literal {
            output
                .import_actions
                .entry(specifier)
                .or_insert(ImportAction::Add { span });
        }
        if !non_literal.is_empty() {
            output.annotations.set(&NON_LITERAL_IMPORTS, &non_literal);
        }
        if !patterns.is_empty() {
            patterns.sort_unstable();
            patterns.dedup();
            output.annotations.set(&IMPORT_PATTERNS, &patterns);
        }
        output
    }
}

fn import_pattern(source: &Expression<'_>) -> Option<String> {
    match source.get_inner_expression() {
        Expression::TemplateLiteral(template) => template_pattern(template),
        other => package_file_pattern(other),
    }
}

struct ImportVisitor<'s, 'i> {
    source: &'s str,
    interner: &'i mut Interner,
    literal: Vec<(ModuleSpecifier, Span)>,
    non_literal: Vec<NonLiteralSpecifier>,
    patterns: Vec<String>,
}

impl<'a> Visit<'a> for ImportVisitor<'_, '_> {
    fn visit_import_expression(&mut self, expression: &ImportExpression<'a>) {
        let span = Span {
            start: expression.span.start,
            end: expression.span.end,
        };
        match literal_specifier(&expression.source) {
            Some(specifier) => self
                .literal
                .push((ModuleSpecifier::new(self.interner.intern(specifier)), span)),
            None => match import_pattern(&expression.source) {
                Some(pattern) => self.patterns.push(pattern),
                None => self.non_literal.push(NonLiteralSpecifier::at(
                    self.source,
                    span,
                    "import",
                    expression.source.span(),
                )),
            },
        }
        walk::walk_import_expression(self, expression);
    }
}
