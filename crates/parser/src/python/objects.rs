use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use tree_sitter::Node;

use super::analysis::{is_exactly, Analysis, Binding, ScopeRef};
use super::helpers::returned_part;
use super::paths::PathEval;
use super::syntax::{
    named_children, parameter_form, text, unwrap_parentheses, Args, ParameterForm,
};

const LITERAL_KINDS: &[&str] = &["integer", "float", "true", "false", "none"];

const MUTATIONS: &[&str] = &["assignment", "augmented_assignment", "delete_statement"];

const DATACLASS_OPTIONS: &[&str] = &["frozen"];

enum RecordShape {
    Declared,
    Initialised,
}

type IdentifierUses<'t> = HashMap<&'t str, Vec<Node<'t>>>;

/// The identifier uses of each scope and the field check of each record name.
/// One pass over a scope indexes it, so the object rule stays linear in the scope size.
#[derive(Default)]
pub(super) struct RecordUseIndex<'t> {
    uses: RefCell<HashMap<usize, Rc<IdentifierUses<'t>>>>,
    field_reads: RefCell<HashMap<(usize, &'t str), bool>>,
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
        let Some(fields) = self.builds_temporary_record(value, index, scope, depth) else {
            return false;
        };
        self.reads_only_fields(chain[found_at].node, name, &fields)
    }

    fn builds_temporary_record(
        &self,
        value: Node<'t>,
        index: Option<usize>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<Vec<Vec<&'t str>>> {
        let value = unwrap_parentheses(value);
        if index.is_none() {
            if let Some(fields) = self.record_fields(value, chain) {
                return self
                    .has_temporary_fields(value, chain, depth)
                    .then_some(vec![fields]);
            }
        }
        let call = self.helper_call(value, chain)?;
        call.returns
            .iter()
            .map(|returned| {
                let part = unwrap_parentheses(returned_part(*returned, index)?);
                self.within(&call, || {
                    let fields = self.record_fields(part, &call.chain)?;
                    self.has_temporary_fields(part, &call.chain, depth)
                        .then_some(fields)
                })
            })
            .collect()
    }

    fn has_temporary_fields(&self, call: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        let args = Args::of(call, self.source);
        !args.opaque
            && args.values().all(|argument| {
                is_literal(argument)
                    || self.eval_path(argument, chain, depth + 1) == PathEval::External
            })
    }

    fn identifier_uses(&self, scope: Node<'t>) -> Rc<IdentifierUses<'t>> {
        if let Some(found) = self.record_uses.uses.borrow().get(&scope.id()) {
            return found.clone();
        }
        let mut uses: IdentifierUses<'t> = HashMap::new();
        let mut pending = vec![scope];
        while let Some(node) = pending.pop() {
            if node.kind() == "identifier" {
                uses.entry(text(node, self.source)).or_default().push(node);
            }
            pending.extend(named_children(node));
        }
        let uses = Rc::new(uses);
        self.record_uses
            .uses
            .borrow_mut()
            .insert(scope.id(), uses.clone());
        uses
    }

    fn reads_only_fields(&self, scope: Node<'t>, name: &'t str, fields: &[Vec<&'t str>]) -> bool {
        let key = (scope.id(), name);
        if let Some(found) = self.record_uses.field_reads.borrow().get(&key) {
            return *found;
        }
        let uses = self.identifier_uses(scope);
        let only_fields = uses.get(name).is_none_or(|nodes| {
            nodes.iter().all(|node| {
                is_binding_target(*node)
                    || self.read_field(*node).is_some_and(|field| {
                        fields.iter().all(|declared| declared.contains(&field))
                    })
            })
        });
        self.record_uses
            .field_reads
            .borrow_mut()
            .insert(key, only_fields);
        only_fields
    }

    fn read_field(&self, identifier: Node<'t>) -> Option<&'t str> {
        let attribute = identifier
            .parent()
            .filter(|parent| parent.kind() == "attribute")
            .filter(|parent| parent.child_by_field_name("object") == Some(identifier))?;
        let is_target = attribute.parent().is_some_and(|parent| {
            MUTATIONS.contains(&parent.kind())
                && parent
                    .child_by_field_name("left")
                    .is_none_or(|left| left == attribute)
        });
        if is_target || is_inside_target(attribute) {
            return None;
        }
        let field = text(attribute.child_by_field_name("attribute")?, self.source);
        (!is_dunder(field)).then_some(field)
    }

    fn record_fields(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<Vec<&'t str>> {
        if call.kind() != "call" {
            return None;
        }
        let function = call.child_by_field_name("function")?;
        if self
            .dotted_names(function)
            .is_some_and(|names| is_exactly(&names, &["types", "SimpleNamespace"]))
        {
            return self.namespace_keywords(call);
        }
        let (class, scope) = self.local_class(function, chain)?;
        if !self.is_only_called(scope, function) {
            return None;
        }
        let shape = self.record_shape(class)?;
        self.record_body_fields(class.child_by_field_name("body")?, &shape)
    }

    fn namespace_keywords(&self, call: Node<'t>) -> Option<Vec<&'t str>> {
        let arguments = call.child_by_field_name("arguments")?;
        let mut keywords = Vec::new();
        for argument in named_children(arguments) {
            if argument.kind() != "keyword_argument" {
                return None;
            }
            keywords.push(text(argument.child_by_field_name("name")?, self.source));
        }
        Some(keywords)
    }

    fn is_only_called(&self, scope: Node<'t>, class_name: Node<'t>) -> bool {
        let name = text(class_name, self.source);
        let root = root_of(scope);
        self.identifier_uses(root)
            .get(name)
            .is_none_or(|nodes| nodes.iter().all(|node| is_callee_or_definition(*node)))
    }

    fn local_class(
        &self,
        function: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(Node<'t>, Node<'t>)> {
        if function.kind() != "identifier" {
            return None;
        }
        let name = text(function, self.source);
        if self.is_reassigned(name) {
            return None;
        }
        let (found_at, bindings) = self.lookup(name, chain)?;
        let [Binding::Rebound | Binding::Other] = bindings else {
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
            .map(|class| (class, scope))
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
                    && args
                        .keyword_names()
                        .all(|name| DATACLASS_OPTIONS.contains(&name))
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

    fn record_body_fields(&self, body: Node<'t>, shape: &RecordShape) -> Option<Vec<&'t str>> {
        let mut fields = Vec::new();
        let mut has_init = false;
        for statement in named_children(body) {
            match (statement.kind(), shape) {
                ("pass_statement", _) => {}
                ("expression_statement", RecordShape::Declared) => {
                    for expression in named_children(statement) {
                        fields.extend(self.declared_field(expression)?);
                    }
                }
                ("expression_statement", RecordShape::Initialised) => {
                    if !named_children(statement)
                        .iter()
                        .all(|expression| expression.kind() == "string")
                    {
                        return None;
                    }
                }
                ("function_definition", RecordShape::Initialised) if !has_init => {
                    let name = statement.child_by_field_name("name")?;
                    if text(name, self.source) != "__init__" {
                        return None;
                    }
                    has_init = true;
                    fields.extend(self.stored_fields(statement)?);
                }
                _ => return None,
            }
        }
        (has_init || matches!(shape, RecordShape::Declared)).then_some(fields)
    }

    fn declared_field(&self, expression: Node<'t>) -> Option<Option<&'t str>> {
        match expression.kind() {
            "string" => Some(None),
            "assignment" => {
                let left = expression
                    .child_by_field_name("left")
                    .filter(|left| left.kind() == "identifier")?;
                let value_is_literal = expression
                    .child_by_field_name("right")
                    .is_none_or(is_literal);
                value_is_literal.then_some(Some(text(left, self.source)))
            }
            _ => None,
        }
    }

    fn stored_fields(&self, init: Node<'t>) -> Option<Vec<&'t str>> {
        if !self.stores_only_parameters(init) {
            return None;
        }
        let body = init.child_by_field_name("body")?;
        Some(
            named_children(body)
                .into_iter()
                .flat_map(named_children)
                .filter_map(|expression| expression.child_by_field_name("left"))
                .filter_map(|left| left.child_by_field_name("attribute"))
                .map(|attribute| text(attribute, self.source))
                .collect(),
        )
    }

    fn stores_only_parameters(&self, init: Node<'t>) -> bool {
        let Some(parameters) = init.child_by_field_name("parameters") else {
            return false;
        };
        let mut names = Vec::new();
        for parameter in named_children(parameters) {
            match parameter_form(parameter) {
                Some(ParameterForm::Plain(name)) => names.push(text(name, self.source)),
                Some(ParameterForm::Default { name, value }) if is_literal(value) => {
                    names.push(text(name, self.source))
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

fn is_dunder(name: &str) -> bool {
    name.starts_with("__") && name.ends_with("__")
}

fn is_callee_or_definition(identifier: Node<'_>) -> bool {
    identifier
        .parent()
        .is_some_and(|parent| match parent.kind() {
            "call" => parent.child_by_field_name("function") == Some(identifier),
            "class_definition" => parent.child_by_field_name("name") == Some(identifier),
            _ => false,
        })
}

fn root_of(node: Node<'_>) -> Node<'_> {
    let mut current = node;
    while let Some(parent) = current.parent() {
        current = parent;
    }
    current
}
