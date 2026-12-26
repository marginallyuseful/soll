use oxc_ast::ast::{Argument, CallExpression, Expression, TemplateLiteral};
use soll_core::annotations::{AnnotationKey, TypeTag};

pub const IMPORT_PATTERNS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("import_patterns", TypeTag::VecString);

pub const PACKAGE_FILE_PREFIX: &str = "package:";

pub fn template_pattern(template: &TemplateLiteral<'_>) -> Option<String> {
    if template.is_no_substitution_template() {
        return None;
    }
    let mut pattern = String::new();
    for (index, quasi) in template.quasis.iter().enumerate() {
        let text = quasi.value.cooked.as_ref()?.as_str();
        if text.contains(['*', '?', '[', '{']) && index + 1 < template.quasis.len() {
            return None;
        }
        pattern.push_str(text);
        if index + 1 < template.quasis.len() {
            pattern.push('*');
        }
    }
    let pattern = pattern
        .split_once(['?', '#'])
        .map_or(pattern.as_str(), |(path, _)| path);
    let relative = pattern.starts_with("./") || pattern.starts_with("../");
    let file_name = pattern.rsplit('/').next().unwrap_or_default();
    let has_extension = file_name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !(stem.is_empty() && extension.is_empty()) && !extension.contains('*')
    });
    (relative && has_extension && pattern.contains('*')).then(|| pattern.to_string())
}

pub fn package_file_pattern(expression: &Expression<'_>) -> Option<String> {
    let Expression::CallExpression(call) = expression.get_inner_expression() else {
        return None;
    };
    if !is_path_join_or_resolve(call) {
        return None;
    }
    let [Argument::Identifier(_), .., last] = call.arguments.as_slice() else {
        return None;
    };
    let Argument::StringLiteral(name) = last else {
        return None;
    };
    let name = name.value.as_str();
    let plain = !name.is_empty()
        && !name.starts_with('/')
        && !name.split('/').any(|part| matches!(part, ".." | "."))
        && name
            .rsplit('/')
            .next()
            .is_some_and(|file| file.contains('.'));
    plain.then(|| format!("{PACKAGE_FILE_PREFIX}{name}"))
}

fn is_path_join_or_resolve(call: &CallExpression<'_>) -> bool {
    match call.callee.get_inner_expression() {
        Expression::StaticMemberExpression(member) => {
            matches!(member.property.name.as_str(), "join" | "resolve")
                && matches!(&member.object, Expression::Identifier(object) if object.name == "path")
        }
        _ => false,
    }
}
