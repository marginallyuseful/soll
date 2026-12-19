use tree_sitter::Node;

use super::analysis::{is_exactly, Analysis, Binding, ScopeRef};
use super::helpers::returned_part;
use super::paths::PathEval;
use super::syntax::{named_children, text, unwrap_parentheses, Args};

const LITERAL_KINDS: &[&str] = &["integer", "float", "true", "false", "none"];

const OPEN_ATTRIBUTE_METHODS: &[&str] = &[
    "__init__",
    "__new__",
    "__post_init__",
    "__getattr__",
    "__getattribute__",
    "__init_subclass__",
    "__class_getitem__",
];

const MUTATIONS: &[&str] = &["assignment", "augmented_assignment", "delete_statement"];

enum RecordShape {
    Declared,
    Initialised,
}

impl<'t> Analysis<'t> {
    /// Tells if `object.field` reads a field of a record that only temporary paths and literals fill.
    /// The record comes from a dataclass, a NamedTuple, a SimpleNamespace or a plain class of this file.
    pub(super) fn is_temporary_record(
        &self,
        object: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        if object.kind() != "identifier" {
            return false;
        }
        let name = text(object, self.source);
        if self.is_reassigned(name) {
            return false;
        }
        let Some((found_at, bindings)) = self.lookup(name, chain) else {
            return false;
        };
        let scope = &chain[..=found_at];
        let (value, index) = match bindings {
            [Binding::Assign(value)] => (*value, None),
            [Binding::Unpack { value, index }] => (*value, Some(*index)),
            _ => return false,
        };
        self.reads_only_fields(chain[found_at].node, name)
            && self.builds_temporary_record(value, index, scope, depth)
    }

    fn builds_temporary_record(
        &self,
        value: Node<'t>,
        index: Option<usize>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        let value = unwrap_parentheses(value);
        if index.is_none() && self.is_record_constructor(value, chain) {
            return self.has_temporary_fields(value, chain, depth);
        }
        let Some(call) = self.helper_call(value, chain) else {
            return false;
        };
        call.returns.iter().all(|returned| {
            returned_part(*returned, index).is_some_and(|part| {
                let part = unwrap_parentheses(part);
                self.within(&call, || {
                    self.is_record_constructor(part, &call.chain)
                        && self.has_temporary_fields(part, &call.chain, depth)
                })
            })
        })
    }

    fn has_temporary_fields(&self, call: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        let args = Args::of(call, self.source);
        !args.opaque
            && args.values().all(|argument| {
                is_literal(argument)
                    || self.eval_path(argument, chain, depth + 1) == PathEval::External
            })
    }

    fn reads_only_fields(&self, scope: Node<'t>, name: &str) -> bool {
        let mut pending = vec![scope];
        while let Some(node) = pending.pop() {
            if node.kind() == "identifier"
                && text(node, self.source) == name
                && !is_field_read(node)
                && !is_binding_target(node)
            {
                return false;
            }
            pending.extend(named_children(node));
        }
        true
    }

    fn is_record_constructor(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        if call.kind() != "call" {
            return false;
        }
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        if self
            .dotted_names(function)
            .is_some_and(|names| is_exactly(&names, &["types", "SimpleNamespace"]))
        {
            return Args::of(call, self.source).positional_count() == 0;
        }
        let Some(class) = self.local_class(function, chain) else {
            return false;
        };
        self.record_shape(class)
            .is_some_and(|shape| self.has_record_body(class.child_by_field_name("body"), &shape))
    }

    fn local_class(&self, function: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<Node<'t>> {
        if function.kind() != "identifier" {
            return None;
        }
        let name = text(function, self.source);
        if self.is_reassigned(name) {
            return None;
        }
        let (found_at, bindings) = self.lookup(name, chain)?;
        let [Binding::Other] = bindings else {
            return None;
        };
        let scope = chain[found_at].node;
        let statements = scope.child_by_field_name("body").unwrap_or(scope);
        named_children(statements)
            .into_iter()
            .filter_map(|statement| match statement.kind() {
                "decorated_definition" => statement.child_by_field_name("definition"),
                _ => Some(statement),
            })
            .find(|definition| {
                definition.kind() == "class_definition"
                    && definition
                        .child_by_field_name("name")
                        .is_some_and(|found| text(found, self.source) == name)
            })
    }

    fn record_shape(&self, class: Node<'t>) -> Option<RecordShape> {
        let bases = class
            .child_by_field_name("superclasses")
            .map(named_children)
            .unwrap_or_default();
        let decorators: Vec<Node<'t>> = class
            .parent()
            .filter(|parent| parent.kind() == "decorated_definition")
            .map(|parent| {
                named_children(parent)
                    .into_iter()
                    .filter(|child| child.kind() == "decorator")
                    .collect()
            })
            .unwrap_or_default();
        match (bases.as_slice(), decorators.as_slice()) {
            ([], [decorator]) if self.is_dataclass_decorator(*decorator) => {
                Some(RecordShape::Declared)
            }
            ([base], []) if self.is_named(*base, &["typing", "NamedTuple"]) => {
                Some(RecordShape::Declared)
            }
            ([], []) => Some(RecordShape::Initialised),
            _ => None,
        }
    }

    fn is_dataclass_decorator(&self, decorator: Node<'t>) -> bool {
        let Some(expression) = named_children(decorator).into_iter().next() else {
            return false;
        };
        match expression.kind() {
            "call" => {
                let args = Args::of(expression, self.source);
                args.positional_count() == 0
                    && !args.opaque
                    && expression
                        .child_by_field_name("function")
                        .is_some_and(|function| {
                            self.is_named(function, &["dataclasses", "dataclass"])
                        })
            }
            _ => self.is_named(expression, &["dataclasses", "dataclass"]),
        }
    }

    fn is_named(&self, node: Node<'t>, expected: &[&str]) -> bool {
        self.dotted_names(node)
            .is_some_and(|names| is_exactly(&names, expected))
    }

    fn has_record_body(&self, body: Option<Node<'t>>, shape: &RecordShape) -> bool {
        let Some(body) = body else {
            return false;
        };
        let mut has_init = false;
        let statements_fit =
            named_children(body)
                .into_iter()
                .all(|statement| match statement.kind() {
                    "pass_statement" => true,
                    "expression_statement" => named_children(statement)
                        .into_iter()
                        .all(|expression| self.is_field_declaration(expression)),
                    "function_definition" => {
                        let name = statement
                            .child_by_field_name("name")
                            .map_or("", |name| text(name, self.source));
                        match (name, shape) {
                            ("__init__", RecordShape::Initialised) => {
                                has_init = true;
                                self.stores_only_parameters(statement)
                            }
                            _ => {
                                !OPEN_ATTRIBUTE_METHODS.contains(&name)
                                    && !mutates_attributes(statement)
                            }
                        }
                    }
                    _ => false,
                });
        statements_fit && (has_init || matches!(shape, RecordShape::Declared))
    }

    fn is_field_declaration(&self, expression: Node<'t>) -> bool {
        match expression.kind() {
            "string" => true,
            "assignment" => {
                let target_is_name = expression
                    .child_by_field_name("left")
                    .is_some_and(|left| left.kind() == "identifier");
                let value_is_literal = expression
                    .child_by_field_name("right")
                    .is_none_or(is_literal);
                target_is_name && value_is_literal
            }
            _ => false,
        }
    }

    fn stores_only_parameters(&self, init: Node<'t>) -> bool {
        let Some(parameters) = init.child_by_field_name("parameters") else {
            return false;
        };
        let mut names = Vec::new();
        for parameter in named_children(parameters) {
            match parameter.kind() {
                "identifier" => names.push(text(parameter, self.source)),
                "typed_parameter" => match named_children(parameter).first() {
                    Some(name) if name.kind() == "identifier" => {
                        names.push(text(*name, self.source))
                    }
                    _ => return false,
                },
                "default_parameter" | "typed_default_parameter" => {
                    let default_is_literal = parameter
                        .child_by_field_name("value")
                        .is_some_and(is_literal);
                    match parameter.child_by_field_name("name") {
                        Some(name) if default_is_literal => names.push(text(name, self.source)),
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
        let Some((instance, fields)) = names.split_first() else {
            return false;
        };
        init.child_by_field_name("body").is_some_and(|body| {
            named_children(body).into_iter().all(|statement| {
                statement.kind() == "expression_statement"
                    && named_children(statement)
                        .into_iter()
                        .all(|expression| self.stores_parameter(expression, instance, fields))
            })
        })
    }

    fn stores_parameter(&self, expression: Node<'t>, instance: &str, fields: &[&str]) -> bool {
        if expression.kind() == "string" {
            return true;
        }
        if expression.kind() != "assignment" || expression.child_by_field_name("type").is_some() {
            return false;
        }
        let target_is_field = expression
            .child_by_field_name("left")
            .filter(|left| left.kind() == "attribute")
            .and_then(|left| left.child_by_field_name("object"))
            .is_some_and(|object| {
                object.kind() == "identifier" && text(object, self.source) == instance
            });
        let value_is_parameter = expression
            .child_by_field_name("right")
            .is_some_and(|right| {
                is_literal(right)
                    || (right.kind() == "identifier" && fields.contains(&text(right, self.source)))
            });
        target_is_field && value_is_parameter
    }
}

fn is_literal(node: Node<'_>) -> bool {
    let node = unwrap_parentheses(node);
    LITERAL_KINDS.contains(&node.kind())
        || (node.kind() == "string"
            && named_children(node)
                .iter()
                .all(|part| part.kind() != "interpolation"))
}

fn is_field_read(identifier: Node<'_>) -> bool {
    let Some(attribute) = identifier
        .parent()
        .filter(|parent| parent.kind() == "attribute")
        .filter(|parent| parent.child_by_field_name("object") == Some(identifier))
    else {
        return false;
    };
    let is_target = attribute.parent().is_some_and(|parent| {
        MUTATIONS.contains(&parent.kind())
            && parent
                .child_by_field_name("left")
                .is_none_or(|left| left == attribute)
    });
    !is_target && !is_inside_target(attribute)
}

fn is_inside_target(node: Node<'_>) -> bool {
    let mut current = node;
    while let Some(parent) = current.parent() {
        if matches!(
            parent.kind(),
            "assignment" | "augmented_assignment" | "for_statement"
        ) {
            return parent.child_by_field_name("left") == Some(current);
        }
        if parent.kind() == "delete_statement" {
            return true;
        }
        if !matches!(
            parent.kind(),
            "pattern_list" | "tuple_pattern" | "list_pattern" | "tuple" | "list"
        ) {
            return false;
        }
        current = parent;
    }
    false
}

fn is_binding_target(identifier: Node<'_>) -> bool {
    let mut current = identifier;
    while let Some(parent) = current.parent() {
        match parent.kind() {
            "assignment" => return parent.child_by_field_name("left") == Some(current),
            "pattern_list" | "tuple_pattern" => current = parent,
            _ => return false,
        }
    }
    false
}

fn mutates_attributes(function: Node<'_>) -> bool {
    let mut pending = vec![function];
    while let Some(node) = pending.pop() {
        if MUTATIONS.contains(&node.kind())
            && node
                .child_by_field_name("left")
                .is_none_or(|left| left.kind() != "identifier")
        {
            return true;
        }
        pending.extend(named_children(node));
    }
    false
}
