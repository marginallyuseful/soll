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
    pub import_argument: Option<(u32, u32)>,
}

impl soll_core::annotations::OrderedPayload for NonLiteralSpecifier {}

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
            import_argument: None,
        }
    }

    pub fn with_import_argument(mut self, import: Option<oxc_span::Span>) -> Self {
        self.import_argument = import.map(|import| (import.start, import.end));
        self
    }

    fn has_as_path(&self, import: &Self) -> bool {
        self.import_argument == Some((import.start, import.end))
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

/// Returns the package name that opens a template literal with substitutions.
///
/// The first static part of the template must hold a bare package name (scoped
/// or not) that ends at a `/`: `` `pkg/sub/${name}.js` `` gives `pkg` and
/// `` `@scope/pkg/${x}` `` gives `@scope/pkg`. A prefix without a closing `/`
/// after the name (`` `pkg${suffix}` ``), a relative path, a URL and a
/// template that starts with a substitution give `None`, because the name is
/// not known then.
pub fn template_package_prefix<'a>(expression: &'a Expression<'_>) -> Option<&'a str> {
    let Expression::TemplateLiteral(template) = expression.get_inner_expression() else {
        return None;
    };
    if template.is_no_substitution_template() {
        return None;
    }
    let prefix = template.quasis.first()?.value.cooked.as_ref()?.as_str();
    package_name_before_slash(prefix)
}

fn package_name_before_slash(prefix: &str) -> Option<&str> {
    let (scope_len, rest) = match prefix.strip_prefix('@') {
        Some(after_at) => {
            let slash = after_at.find('/')?;
            if !is_package_segment(&after_at[..slash]) {
                return None;
            }
            (slash + 2, &after_at[slash + 1..])
        }
        None => (0, prefix),
    };
    let name_len = rest.find('/')?;
    is_package_segment(&rest[..name_len]).then(|| &prefix[..scope_len + name_len])
}

fn is_package_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with(['.', '_'])
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~'))
}

/// Returns the specifier that a `require.resolve` or `import.meta.resolve` call records.
///
/// A string literal gives its text. A template literal with a package prefix
/// gives the package name, as [`template_package_prefix`] defines it.
pub fn resolve_call_specifier<'a>(expression: &'a Expression<'_>) -> Option<&'a str> {
    literal_specifier(expression).or_else(|| template_package_prefix(expression))
}

/// Tells whether `callee` is `require.resolve` or `import.meta.resolve`.
pub fn is_resolve_callee(callee: &Expression<'_>) -> bool {
    let Expression::StaticMemberExpression(member) = callee.get_inner_expression() else {
        return false;
    };
    if member.property.name.as_str() != "resolve" {
        return false;
    }
    match member.object.get_inner_expression() {
        Expression::Identifier(id) => id.name.as_str() == "require",
        Expression::MetaProperty(meta) => {
            meta.meta.name.as_str() == "import" && meta.property.name.as_str() == "meta"
        }
        _ => false,
    }
}

pub fn report_non_literal_specifiers(
    annotations: &Annotations,
    file: &str,
    diagnostics: &mut DiagnosticBag,
) {
    let mocks = annotations
        .get(&NON_LITERAL_VITEST_MOCKS)
        .unwrap_or_default();
    let imports = annotations.get(&NON_LITERAL_IMPORTS).unwrap_or_default();
    let mut sites: Vec<NonLiteralSpecifier> = imports
        .into_iter()
        .filter(|import| !mocks.iter().any(|mock| mock.has_as_path(import)))
        .chain(mocks.iter().cloned())
        .collect();
    sites.sort_unstable_by_key(|site| (site.start, site.end));
    sites.dedup();
    for site in &sites {
        diagnostics.push(site.to_diagnostic(file));
    }
}
