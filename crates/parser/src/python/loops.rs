use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeKind, ScopeRef};
use super::syntax::{named_children, text, unwrap_parentheses};

const SEQUENCES: &[&str] = &["list", "tuple", "set"];

const TUPLE_TARGETS: &[&str] = &["pattern_list", "tuple_pattern", "list_pattern"];

const SPLATS: &[&str] = &["list_splat", "dictionary_splat", "parenthesized_list_splat"];

const DICT_VIEWS: &[&str] = &["items", "keys", "values"];

const LIST_MUTATORS: &[&str] = &["append", "extend", "insert"];

const LOOP_KINDS: &[&str] = &["for_statement", "for_in_clause"];

/// One occurrence of a name in its scope, as a reader of a container value sees it.
/// A reader reads the container by value only when each occurrence keeps the value known.
#[derive(Clone, Copy)]
pub(super) enum ContainerUse<'t> {
    Assigned,
    Extended(Node<'t>),
    Mutated(Node<'t>),
    Copied,
    Viewed(Node<'t>),
    Read(Node<'t>),
}

type ScopeUses<'t> = HashMap<String, Vec<ContainerUse<'t>>>;

/// The container uses of each scope, built in one walk of the scope on first request.
#[derive(Default)]
pub(super) struct ContainerUseIndex<'t> {
    scopes: RefCell<HashMap<usize, Rc<ScopeUses<'t>>>>,
}

/// The values that the target names of one loop pass take: each name with its element node.
pub(super) type LoopPass<'t> = Vec<(String, Node<'t>)>;

/// The value of a loop target name while the extractor visits one pass of the loop body.
pub(super) struct ActiveElement<'t> {
    pub(super) element: Node<'t>,
    pub(super) outer: bool,
}

impl<'t> Analysis<'t> {
    /// Gives one pass for each element of a literal list, tuple or set that a loop iterates.
    /// Gives `None` when an element does not fit the target or when the body rebinds a target name.
    pub(super) fn literal_loop_passes(
        &self,
        clause: Node<'t>,
        body: Node<'t>,
        scope: ScopeRef<'t>,
    ) -> Option<Vec<LoopPass<'t>>> {
        let left = clause.child_by_field_name("left")?;
        let right = clause.child_by_field_name("right")?;
        let elements = sequence_items(right).or_else(|| self.dict_view_items(right, scope))?;
        if elements.is_empty() || !self.take_loop_passes(clause, elements.len()) {
            return None;
        }
        let passes = elements
            .into_iter()
            .map(|element| self.target_parts(left, element))
            .collect::<Option<Vec<_>>>()?;
        let names_are_stable = passes[0]
            .iter()
            .all(|(name, _)| self.is_bound_only_by_the_loop(scope, name, right, body));
        names_are_stable.then_some(passes)
    }

    pub(super) fn activate_loop_pass(&self, right: Node<'t>, pass: &LoopPass<'t>) {
        let mut elements = self.loop_elements.borrow_mut();
        for (name, element) in pass {
            elements.insert((right.id(), name.clone()), *element);
        }
    }

    pub(super) fn deactivate_loop_pass(&self, right: Node<'t>, pass: &LoopPass<'t>) {
        let mut elements = self.loop_elements.borrow_mut();
        for (name, _) in pass {
            elements.remove(&(right.id(), name.clone()));
        }
    }

    pub(super) fn active_element(
        &self,
        name: &str,
        bindings: &[Binding<'t>],
    ) -> Option<ActiveElement<'t>> {
        let elements = self.loop_elements.borrow();
        bindings.iter().find_map(|binding| {
            let (right, outer) = match binding {
                Binding::Loop(right) => (right, false),
                Binding::OuterLoop(right) => (right, true),
                _ => return None,
            };
            elements
                .get(&(right.id(), name.to_string()))
                .map(|element| ActiveElement {
                    element: *element,
                    outer,
                })
        })
    }

    fn target_parts(&self, left: Node<'t>, element: Node<'t>) -> Option<LoopPass<'t>> {
        if left.kind() == "identifier" && element.kind() != "pair" {
            return Some(vec![(text(left, self.source).to_string(), element)]);
        }
        if !TUPLE_TARGETS.contains(&left.kind()) {
            return None;
        }
        let names = items(left);
        let parts = element_parts(element).filter(|parts| parts.len() == names.len())?;
        names
            .into_iter()
            .zip(parts)
            .map(|(name, part)| {
                (name.kind() == "identifier").then(|| (text(name, self.source).to_string(), part))
            })
            .collect()
    }

    /// Gives the entries, keys or values of a literal dict that `items()`, `keys()` or `values()` returns.
    /// The dict is a literal or a name with one assignment of a literal and no mutation.
    fn dict_view_items(&self, call: Node<'t>, scope: ScopeRef<'t>) -> Option<Vec<Node<'t>>> {
        let call = unwrap_parentheses(call);
        let function = call.child_by_field_name("function")?;
        let arguments = call.child_by_field_name("arguments")?;
        let view = text(function.child_by_field_name("attribute")?, self.source);
        if function.kind() != "attribute"
            || !DICT_VIEWS.contains(&view)
            || !items(arguments).is_empty()
        {
            return None;
        }
        let dict = self.literal_dict(function.child_by_field_name("object")?, scope)?;
        let entries = items(dict);
        if entries.iter().any(|entry| entry.kind() != "pair") {
            return None;
        }
        let field = match view {
            "keys" => "key",
            "values" => "value",
            _ => return Some(entries),
        };
        entries
            .into_iter()
            .map(|entry| entry.child_by_field_name(field))
            .collect()
    }

    fn literal_dict(&self, object: Node<'t>, scope: ScopeRef<'t>) -> Option<Node<'t>> {
        let object = unwrap_parentheses(object);
        let dict = match object.kind() {
            "identifier" => {
                let name = text(object, self.source);
                if self.is_reassigned(name)
                    || self.is_mutated(name)
                    || !self.is_read_only_by_loops(scope.node, name)
                {
                    return None;
                }
                match self.scope_bindings(scope, name) {
                    [Binding::Assign(value)] => unwrap_parentheses(*value),
                    _ => return None,
                }
            }
            _ => object,
        };
        (dict.kind() == "dictionary").then_some(dict)
    }

    fn is_read_only_by_loops(&self, scope: Node<'t>, name: &str) -> bool {
        self.container_uses(scope, name)
            .iter()
            .all(|usage| match usage {
                ContainerUse::Assigned => true,
                ContainerUse::Viewed(call) => is_loop_iterable(*call),
                _ => false,
            })
    }

    /// Gives each occurrence of a name in a scope, in source order.
    /// A nested function that binds the name has its own variable, so its body does not count.
    pub(super) fn container_uses(&self, scope: Node<'t>, name: &str) -> Vec<ContainerUse<'t>> {
        let cached = self
            .container_uses
            .scopes
            .borrow()
            .get(&scope.id())
            .cloned();
        let uses = cached.unwrap_or_else(|| {
            let built = Rc::new(self.scope_uses(scope));
            self.container_uses
                .scopes
                .borrow_mut()
                .insert(scope.id(), Rc::clone(&built));
            built
        });
        uses.get(name).cloned().unwrap_or_default()
    }

    fn scope_uses(&self, scope: Node<'t>) -> ScopeUses<'t> {
        let mut uses = ScopeUses::new();
        let mut pending = vec![scope];
        while let Some(node) = pending.pop() {
            pending.extend(named_children(node).into_iter().rev());
            if node.kind() != "identifier" || !is_name_reference(node) {
                continue;
            }
            let name = text(node, self.source);
            if self.is_shadowed(node, scope, name) {
                continue;
            }
            uses.entry(name.to_string())
                .or_default()
                .push(self.container_use(node));
        }
        uses
    }

    fn is_shadowed(&self, identifier: Node<'t>, scope: Node<'t>, name: &str) -> bool {
        if self.is_reassigned(name) {
            return false;
        }
        let mut current = identifier;
        while let Some(parent) = current.parent() {
            if parent.id() == scope.id() {
                return false;
            }
            let is_function_body = matches!(parent.kind(), "function_definition" | "lambda")
                && parent
                    .child_by_field_name("body")
                    .is_some_and(|body| body.id() == current.id());
            let function = ScopeRef {
                node: parent,
                kind: ScopeKind::Function,
            };
            if is_function_body && !self.scope_bindings(function, name).is_empty() {
                return true;
            }
            current = parent;
        }
        false
    }

    fn container_use(&self, identifier: Node<'t>) -> ContainerUse<'t> {
        let Some(parent) = identifier.parent() else {
            return ContainerUse::Read(identifier);
        };
        let is_left = parent
            .child_by_field_name("left")
            .is_some_and(|left| left.id() == identifier.id());
        match parent.kind() {
            "assignment" if is_left => return ContainerUse::Assigned,
            "augmented_assignment" if is_left => {
                let is_plus_equals = parent
                    .child_by_field_name("operator")
                    .is_some_and(|operator| text(operator, self.source) == "+=");
                return match (is_plus_equals, parent.child_by_field_name("right")) {
                    (true, Some(right)) => ContainerUse::Extended(right),
                    _ => ContainerUse::Read(identifier),
                };
            }
            "attribute" => return self.method_use(identifier, parent),
            _ => {}
        }
        if self.is_copied(identifier) {
            ContainerUse::Copied
        } else {
            ContainerUse::Read(identifier)
        }
    }

    fn method_use(&self, identifier: Node<'t>, attribute: Node<'t>) -> ContainerUse<'t> {
        let call = attribute
            .parent()
            .filter(|call| call.kind() == "call")
            .filter(|call| {
                call.child_by_field_name("function")
                    .is_some_and(|function| function.id() == attribute.id())
            });
        let method = attribute
            .child_by_field_name("attribute")
            .map(|method| text(method, self.source));
        let arguments = call
            .and_then(|call| call.child_by_field_name("arguments"))
            .map(items);
        match (call, method, arguments) {
            (Some(_), Some(method), Some(arguments)) if LIST_MUTATORS.contains(&method) => {
                arguments
                    .last()
                    .map_or(ContainerUse::Read(identifier), |last| {
                        ContainerUse::Mutated(*last)
                    })
            }
            (Some(call), Some(method), Some(arguments))
                if DICT_VIEWS.contains(&method) && arguments.is_empty() =>
            {
                ContainerUse::Viewed(call)
            }
            _ => ContainerUse::Read(identifier),
        }
    }

    fn is_copied(&self, identifier: Node<'t>) -> bool {
        let mut current = identifier;
        let mut copied = false;
        while let Some(parent) = current.parent() {
            match parent.kind() {
                "parenthesized_expression" => {}
                "list_splat" => copied = true,
                "list" | "tuple" if current.kind() == "list_splat" => {}
                "binary_operator" if self.operator_is(parent, "+") => copied = true,
                _ => break,
            }
            current = parent;
        }
        copied
    }

    fn is_bound_only_by_the_loop(
        &self,
        scope: ScopeRef<'t>,
        name: &str,
        right: Node<'t>,
        body: Node<'t>,
    ) -> bool {
        let bindings = self.scope_bindings(scope, name);
        let has_own_binding = bindings.iter().any(|binding| {
            matches!(binding, Binding::Loop(node) | Binding::OuterLoop(node) if node.id() == right.id())
        });
        has_own_binding
            && bindings.iter().all(|binding| match binding_node(binding) {
                Some(node) if node.id() == right.id() => true,
                Some(node) => !contains(body, node),
                None => false,
            })
    }
}

fn is_loop_iterable(call: Node<'_>) -> bool {
    call.parent().is_some_and(|parent| {
        LOOP_KINDS.contains(&parent.kind())
            && parent
                .child_by_field_name("right")
                .is_some_and(|right| right.id() == call.id())
    })
}

fn is_name_reference(identifier: Node<'_>) -> bool {
    let Some(parent) = identifier.parent() else {
        return true;
    };
    let is_field = |field: &str| {
        parent
            .child_by_field_name(field)
            .is_some_and(|child| child.id() == identifier.id())
    };
    match parent.kind() {
        "attribute" => !is_field("attribute"),
        "keyword_argument" => !is_field("name"),
        _ => true,
    }
}

fn binding_node<'t>(binding: &Binding<'t>) -> Option<Node<'t>> {
    match binding {
        Binding::Assign(node)
        | Binding::Loop(node)
        | Binding::OuterLoop(node)
        | Binding::Default(node)
        | Binding::With(node)
        | Binding::Function(node)
        | Binding::Unpack { value: node, .. } => Some(*node),
        Binding::Param { .. } | Binding::Import { .. } | Binding::Rebound | Binding::Other => None,
    }
}

fn contains(outer: Node<'_>, inner: Node<'_>) -> bool {
    outer.start_byte() <= inner.start_byte() && inner.end_byte() <= outer.end_byte()
}

fn items(node: Node<'_>) -> Vec<Node<'_>> {
    named_children(node)
        .into_iter()
        .filter(|item| item.kind() != "comment")
        .collect()
}

fn element_parts(element: Node<'_>) -> Option<Vec<Node<'_>>> {
    if element.kind() != "pair" {
        return sequence_items(element);
    }
    let key = element.child_by_field_name("key")?;
    let value = element.child_by_field_name("value")?;
    Some(vec![key, value])
}

fn sequence_items(node: Node<'_>) -> Option<Vec<Node<'_>>> {
    let node = unwrap_parentheses(node);
    if !SEQUENCES.contains(&node.kind()) {
        return None;
    }
    let elements = items(node);
    let has_splat = elements
        .iter()
        .any(|element| SPLATS.contains(&element.kind()));
    (!has_splat).then_some(elements)
}
