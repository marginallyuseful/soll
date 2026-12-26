//! Reads the Sass and Less load paths of a Vite or Vitest config.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrayExpressionElement, AssignmentExpression, BindingIdentifier, BindingProperty,
    ComputedMemberExpression, ExportSpecifier, Expression, IdentifierReference, MemberExpression,
    ObjectExpression, ObjectProperty, ObjectPropertyKind, PropertyDefinition, PropertyKey,
    StaticMemberExpression, StringLiteral, TemplateElement,
};
use oxc_ast_visit::{walk, Visit};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use soll_core::normalize_path;

/// Returns the Sass and Less load paths that a Vite or Vitest config names in `css.preprocessorOptions`.
///
/// An entry is `<dialect>:<path>` with the path relative to the directory of the config,
/// or `!<dialect>:<source text>` for a value that is not a static path.
pub fn stylesheet_load_paths(path: &str, source: &str) -> Vec<String> {
    visit_config(path, source).entries
}

/// Returns whether a config names `preprocessorOptions` in code or in a string.
/// A comment gives `false`. A literal value of the property, and the string key of a literal
/// assignment, give `false`.
pub fn names_preprocessor_options(path: &str, source: &str) -> bool {
    visit_config(path, source).named
}

fn visit_config<'s>(path: &str, source: &'s str) -> OptionsVisitor<'s> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    let mut visitor = OptionsVisitor {
        source,
        entries: Vec::new(),
        named: false,
        parents: Vec::new(),
        literal_targets: HashSet::new(),
        exempt_strings: HashSet::new(),
    };
    visitor.visit_program(&parsed.program);
    visitor
}

const NOT_CSS_OPTION_PATHS: [&[&str]; 2] = [&["build", "lib", "entry"], &["esbuild", "loader"]];

const TEXT_LIMIT: usize = 80;

const OPTIONS_NAME: &str = "preprocessorOptions";

struct OptionsVisitor<'s> {
    source: &'s str,
    entries: Vec<String>,
    named: bool,
    parents: Vec<String>,
    literal_targets: HashSet<Span>,
    exempt_strings: HashSet<Span>,
}

impl<'a> Visit<'a> for OptionsVisitor<'_> {
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        let name = property.key.static_name();
        match name.as_deref() {
            Some("preprocessorOptions") => {
                let literal = is_literal(&property.value);
                if literal {
                    self.exempt_key(&property.key);
                }
                self.named |= !literal;
                self.read_options(&property.value);
            }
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

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        let target = assignment.left.as_member_expression().or_else(|| {
            assignment
                .left
                .get_expression()
                .and_then(|inner| inner.get_inner_expression().as_member_expression())
        });
        if let Some(member) = target {
            if names_options(member) && is_literal(&assignment.right) {
                self.literal_targets.insert(member.span());
                if let MemberExpression::ComputedMemberExpression(computed) = member {
                    self.exempt_expression(&computed.expression);
                }
            }
        }
        walk::walk_assignment_expression(self, assignment);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        if member.property.name == OPTIONS_NAME && !self.literal_targets.contains(&member.span) {
            self.named = true;
        }
        walk::walk_static_member_expression(self, member);
    }

    fn visit_computed_member_expression(&mut self, member: &ComputedMemberExpression<'a>) {
        if computed_names_options(member) && !self.literal_targets.contains(&member.span) {
            self.named = true;
        }
        walk::walk_computed_member_expression(self, member);
    }

    fn visit_binding_property(&mut self, property: &BindingProperty<'a>) {
        let name = property.key.static_name();
        self.named |= name.as_deref() == Some(OPTIONS_NAME);
        walk::walk_binding_property(self, property);
    }

    fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
        self.named |= identifier.name == OPTIONS_NAME;
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        let literal = property.value.as_ref().is_some_and(is_literal);
        if literal {
            self.exempt_key(&property.key);
        }
        self.named |= !literal && property.key.static_name().as_deref() == Some(OPTIONS_NAME);
        walk::walk_property_definition(self, property);
    }

    fn visit_export_specifier(&mut self, specifier: &ExportSpecifier<'a>) {
        self.named |=
            specifier.local.name() == OPTIONS_NAME || specifier.exported.name() == OPTIONS_NAME;
        walk::walk_export_specifier(self, specifier);
    }

    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.named |= identifier.name == OPTIONS_NAME;
    }

    fn visit_string_literal(&mut self, text: &StringLiteral<'a>) {
        self.named |=
            text.value.contains(OPTIONS_NAME) && !self.exempt_strings.contains(&text.span);
    }

    fn visit_template_element(&mut self, element: &TemplateElement<'a>) {
        self.named |= element.value.raw.contains(OPTIONS_NAME)
            && !self.exempt_strings.contains(&element.span);
    }
}

fn names_options(member: &MemberExpression<'_>) -> bool {
    match member {
        MemberExpression::StaticMemberExpression(member) => member.property.name == OPTIONS_NAME,
        MemberExpression::ComputedMemberExpression(member) => computed_names_options(member),
        MemberExpression::PrivateFieldExpression(_) => false,
    }
}

fn computed_names_options(member: &ComputedMemberExpression<'_>) -> bool {
    match member.expression.get_inner_expression() {
        Expression::StringLiteral(text) => text.value == OPTIONS_NAME,
        Expression::TemplateLiteral(template) => {
            template.expressions.is_empty()
                && template.quasis.len() == 1
                && template.quasis[0].value.raw == OPTIONS_NAME
        }
        _ => false,
    }
}

fn is_literal(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BigIntLiteral(_)
            | Expression::StringLiteral(_)
    )
}

impl OptionsVisitor<'_> {
    fn exempt_key(&mut self, key: &PropertyKey<'_>) {
        if let PropertyKey::StringLiteral(text) = key {
            self.exempt_strings.insert(text.span);
        }
    }

    fn exempt_expression(&mut self, expression: &Expression<'_>) {
        match expression.get_inner_expression() {
            Expression::StringLiteral(text) => {
                self.exempt_strings.insert(text.span);
            }
            Expression::TemplateLiteral(template) => {
                if let Some(element) = template.quasis.first() {
                    self.exempt_strings.insert(element.span);
                }
            }
            _ => {}
        }
    }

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
