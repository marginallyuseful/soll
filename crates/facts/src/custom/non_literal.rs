use oxc_ast::ast::Expression;
use serde::{Deserialize, Serialize};
use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{Diagnostic, DiagnosticBag, ErrorCode, LineColumn, Span};

pub const NON_LITERAL_IMPORTS: AnnotationKey<Vec<NonLiteralSpecifier>> =
    AnnotationKey::new("non_literal_imports", TypeTag::VecNonLiteralSpecifier);

pub const NON_LITERAL_VITEST_MOCKS: AnnotationKey<Vec<NonLiteralSpecifier>> =
    AnnotationKey::new("non_literal_vitest_mocks", TypeTag::VecNonLiteralSpecifier);

const CALL_TEXT_LIMIT: usize = 120;

const NON_LITERAL_HELP: &str =
    "the import graph has no edge for this import, so the affected set is incomplete; \
     run the full suite, or use a string literal specifier";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NonLiteralSpecifier {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub call: String,
}

impl NonLiteralSpecifier {
    pub fn at(source: &str, span: Span, callee: &str, argument: oxc_span::Span) -> Self {
        let location = span.start_line_column(source);
        let argument = source
            .get(argument.start as usize..argument.end as usize)
            .unwrap_or_default();
        Self::with_call(format!("{callee}({argument})"), span, location)
    }

    /// Builds the entry of a site that a parser located. `call` is the site text on one line.
    pub fn located(text: &str, span: Span, location: LineColumn) -> Self {
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Self::with_call(one_line, span, location)
    }

    fn with_call(mut call: String, span: Span, location: LineColumn) -> Self {
        if call.chars().count() > CALL_TEXT_LIMIT {
            call = call.chars().take(CALL_TEXT_LIMIT).collect();
            call.push_str("...");
        }
        Self {
            start: span.start,
            end: span.end,
            line: location.line,
            column: location.column,
            call,
        }
    }

    fn to_diagnostic(&self, file: &str) -> Diagnostic {
        Diagnostic::new(
            ErrorCode::UnresolvedImport,
            format!(
                "cannot resolve '{}' from '{}': the specifier is not a string literal",
                self.call, file
            ),
        )
        .with_file(file)
        .with_span(Span {
            start: self.start,
            end: self.end,
        })
        .with_location(LineColumn {
            line: self.line,
            column: self.column,
        })
        .with_help(NON_LITERAL_HELP)
    }
}

pub fn literal_specifier<'a>(expression: &'a Expression<'_>) -> Option<&'a str> {
    match expression.get_inner_expression() {
        Expression::StringLiteral(literal) => Some(literal.value.as_str()),
        Expression::TemplateLiteral(template) if template.is_no_substitution_template() => template
            .quasis[0]
            .value
            .cooked
            .as_ref()
            .map(|cooked| cooked.as_str()),
        _ => None,
    }
}

pub fn report_non_literal_specifiers(
    annotations: &Annotations,
    file: &str,
    diagnostics: &mut DiagnosticBag,
) {
    let mut sites: Vec<NonLiteralSpecifier> = [&NON_LITERAL_IMPORTS, &NON_LITERAL_VITEST_MOCKS]
        .into_iter()
        .filter_map(|key| annotations.get(key))
        .flatten()
        .collect();
    sites.sort_unstable_by_key(|site| (site.start, site.end));
    sites.dedup();
    for site in &sites {
        diagnostics.push(site.to_diagnostic(file));
    }
}
