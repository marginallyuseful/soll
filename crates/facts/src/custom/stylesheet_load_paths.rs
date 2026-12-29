//! Reads the Sass and Less load paths of a Vite or Vitest config.

use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrayExpressionElement, AssignmentExpression, Expression, MemberExpression,
    ObjectExpression, ObjectProperty, ObjectPropertyKind, PropertyDefinition,
};
use oxc_ast_visit::{walk, Visit};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use soll_core::normalize_path;

use crate::extract::MAX_TYPESCRIPT_PARSE_SIZE;

/// Returns the Sass and Less load paths that a Vite or Vitest config names in `css.preprocessorOptions`.
///
/// An entry is `<dialect>:<path>` with the path relative to the directory of the config,
/// or `!<dialect>:<source text>` for a value that is not a static path.
pub fn stylesheet_load_paths(path: &str, source: &str) -> Vec<String> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    let mut visitor = OptionsVisitor {
        source,
        entries: Vec::new(),
        parents: Vec::new(),
    };
    visitor.visit_program(&parsed.program);
    visitor.entries
}

const OPTIONS_NAME: &str = "preprocessorOptions";

/// Returns whether a config has a text occurrence of `preprocessorOptions` that is not proven safe.
///
/// Every text occurrence counts, as in a text search for a substring. An occurrence is proven
/// safe only inside a comment, or as the exact key of a property or an assignment target with
/// a value that is `false`, `true`, `null`, a number or a bigint. A string value can be a path. A file that
/// has a syntax error, or that is above the parse limit, gives `true` when it has the text.
pub fn names_preprocessor_options(path: &str, source: &str) -> bool {
    let mut occurrences = source
        .match_indices(OPTIONS_NAME)
        .map(|(at, _)| at)
        .peekable();
    if occurrences.peek().is_none() {
        return false;
    }
    if source.len() > MAX_TYPESCRIPT_PARSE_SIZE {
        return true;
    }
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if parsed.panicked || !parsed.errors.is_empty() {
        return true;
    }
    let mut finder = SafeSpans {
        spans: parsed
            .program
            .comments
            .iter()
            .map(|comment| comment.span)
            .collect(),
    };
    finder.visit_program(&parsed.program);
    let mut spans = finder.spans;
    spans.sort_by_key(|span| span.start);
    occurrences.any(|at| {
        let end = at + OPTIONS_NAME.len();
        let after = spans.partition_point(|span| span.start as usize <= at);
        after == 0 || (spans[after - 1].end as usize) < end
    })
}

struct SafeSpans {
    spans: Vec<Span>,
}

impl<'a> Visit<'a> for SafeSpans {
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        if !property.computed
            && is_no_path(&property.value)
            && property.key.static_name().as_deref() == Some(OPTIONS_NAME)
        {
            self.spans.push(property.key.span());
        }
        walk::walk_object_property(self, property);
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        if !property.computed
            && property.value.as_ref().is_some_and(is_no_path)
            && property.key.static_name().as_deref() == Some(OPTIONS_NAME)
        {
            self.spans.push(property.key.span());
        }
        walk::walk_property_definition(self, property);
    }

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        let target = assignment.left.as_member_expression().or_else(|| {
            assignment
                .left
                .get_expression()
                .and_then(|inner| inner.get_inner_expression().as_member_expression())
        });
        if is_no_path(&assignment.right) {
            match target {
                Some(MemberExpression::StaticMemberExpression(member)) => {
                    if member.property.name == OPTIONS_NAME {
                        self.spans.push(member.property.span);
                    }
                }
                Some(MemberExpression::ComputedMemberExpression(member)) => {
                    match member.expression.get_inner_expression() {
                        Expression::StringLiteral(text) if text.value == OPTIONS_NAME => {
                            self.spans.push(text.span);
                        }
                        Expression::TemplateLiteral(template)
                            if template.expressions.is_empty()
                                && template.quasis.len() == 1
                                && template.quasis[0].value.raw == OPTIONS_NAME =>
                        {
                            self.spans.push(template.quasis[0].span);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        walk::walk_assignment_expression(self, assignment);
    }
}

const NOT_CSS_OPTION_PATHS: [&[&str]; 2] = [&["build", "lib", "entry"], &["esbuild", "loader"]];

const TEXT_LIMIT: usize = 80;

struct OptionsVisitor<'s> {
    source: &'s str,
    entries: Vec<String>,
    parents: Vec<String>,
}

impl<'a> Visit<'a> for OptionsVisitor<'_> {
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        let name = property.key.static_name();
        match name.as_deref() {
            Some("preprocessorOptions") => self.read_options(&property.value),
            Some("css")
                if !NOT_CSS_OPTION_PATHS
                    .iter()
                    .any(|path| self.parents == *path)
                    && matches!(
                        property.value,
                        Expression::Identifier(_)
                            | Expression::StaticMemberExpression(_)
                            | Expression::CallExpression(_)
                    ) =>
            {
                self.computed("scss", &property.value);
            }
            _ => {}
        }
        self.parents
            .push(name.map_or_else(String::new, |name| name.into_owned()));
        walk::walk_object_property(self, property);
        self.parents.pop();
    }
}

fn is_no_path(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BigIntLiteral(_)
    )
}

impl OptionsVisitor<'_> {
    fn computed(&mut self, dialect: &str, expression: &Expression<'_>) {
        let span = oxc_span::GetSpan::span(expression);
        let text = self
            .source
            .get(span.start as usize..span.end as usize)
            .unwrap_or_default();
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown: String = one_line.chars().take(TEXT_LIMIT).collect();
        self.entries.push(format!("!{dialect}:{shown}"));
    }

    fn read_options(&mut self, value: &Expression<'_>) {
        let Expression::ObjectExpression(options) = value else {
            self.computed("scss", value);
            return;
        };
        for kind in &options.properties {
            let ObjectPropertyKind::ObjectProperty(property) = kind else {
                self.entries.push("!scss:...".to_owned());
                continue;
            };
            let Some(name) = property.key.static_name() else {
                continue;
            };
            let (dialect, keys): (&str, &[&str]) = match name.as_ref() {
                "scss" | "sass" => ("scss", &["loadPaths", "includePaths"]),
                "less" => ("less", &["paths"]),
                _ => continue,
            };
            match &property.value {
                Expression::ObjectExpression(object) => {
                    self.read_dialect(dialect, keys, object);
                }
                other => self.computed(dialect, other),
            }
        }
    }

    fn read_dialect(&mut self, dialect: &str, keys: &[&str], object: &ObjectExpression<'_>) {
        for kind in &object.properties {
            let ObjectPropertyKind::ObjectProperty(property) = kind else {
                self.entries.push(format!("!{dialect}:..."));
                continue;
            };
            let named = property
                .key
                .static_name()
                .is_some_and(|name| keys.contains(&name.as_ref()));
            if !named {
                continue;
            }
            let Expression::ArrayExpression(array) = &property.value else {
                self.computed(dialect, &property.value);
                continue;
            };
            for element in &array.elements {
                match element {
                    ArrayExpressionElement::SpreadElement(_) => {
                        self.entries.push(format!("!{dialect}:..."));
                    }
                    other => match other.as_expression() {
                        Some(expression) => match static_path(expression) {
                            Some(Some(path)) => self.entries.push(format!("{dialect}:{path}")),
                            Some(None) => {}
                            None => self.computed(dialect, expression),
                        },
                        None => self.entries.push(format!("!{dialect}:...")),
                    },
                }
            }
        }
    }
}

fn static_path(expression: &Expression<'_>) -> Option<Option<String>> {
    match expression {
        Expression::StringLiteral(text) => Some(relative(Path::new(text.value.as_str()))),
        Expression::TemplateLiteral(template)
            if template.expressions.is_empty() && template.quasis.len() == 1 =>
        {
            Some(relative(Path::new(template.quasis[0].value.raw.as_str())))
        }
        Expression::ParenthesizedExpression(inner) => static_path(&inner.expression),
        Expression::CallExpression(call) => {
            let name = callee_name(&call.callee)?;
            match name {
                "resolve" | "join" => {
                    let mut arguments = call.arguments.iter();
                    if !is_config_directory(arguments.next()?.as_expression()?) {
                        return None;
                    }
                    let mut path = PathBuf::new();
                    for argument in arguments {
                        let Argument::StringLiteral(text) = argument else {
                            return None;
                        };
                        path.push(text.value.as_str());
                    }
                    Some(relative(&path))
                }
                "fileURLToPath" => {
                    let Some(Argument::NewExpression(url)) = call.arguments.first() else {
                        return None;
                    };
                    let Expression::Identifier(constructor) = &url.callee else {
                        return None;
                    };
                    let mut arguments = url.arguments.iter();
                    let Some(Argument::StringLiteral(text)) = arguments.next() else {
                        return None;
                    };
                    let base = arguments.next()?.as_expression()?;
                    (constructor.name == "URL" && is_import_meta_url(base))
                        .then(|| relative(Path::new(text.value.as_str())))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn callee_name<'e>(callee: &'e Expression<'_>) -> Option<&'e str> {
    match callee {
        Expression::Identifier(identifier) => Some(identifier.name.as_str()),
        Expression::StaticMemberExpression(member) => match &member.object {
            Expression::Identifier(object) if object.name == "path" => {
                Some(member.property.name.as_str())
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_config_directory(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Identifier(identifier) => identifier.name == "__dirname",
        Expression::StaticMemberExpression(member) => {
            member.property.name == "dirname" && is_import_meta(&member.object)
        }
        _ => false,
    }
}

fn is_import_meta_url(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::StaticMemberExpression(member)
        if member.property.name == "url" && is_import_meta(&member.object))
}

fn is_import_meta(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::MetaProperty(meta)
        if meta.meta.name == "import" && meta.property.name == "meta")
}

fn relative(path: &Path) -> Option<String> {
    if path.is_absolute() {
        return None;
    }
    let normalized = normalize_path(path);
    let text = normalized.to_string_lossy().replace('\\', "/");
    Some(if text.is_empty() {
        ".".to_owned()
    } else {
        text
    })
}
