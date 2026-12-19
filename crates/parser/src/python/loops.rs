use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeRef};
use super::syntax::{named_children, text, unwrap_parentheses};

const SEQUENCES: &[&str] = &["list", "tuple", "set"];

const TUPLE_TARGETS: &[&str] = &["pattern_list", "tuple_pattern", "list_pattern"];

const SPLATS: &[&str] = &["list_splat", "dictionary_splat", "parenthesized_list_splat"];

const DICT_VIEWS: &[&str] = &["items", "keys", "values"];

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
        if elements.is_empty() {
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
                if self.is_reassigned(name) || self.is_mutated(name) {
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

fn binding_node<'t>(binding: &Binding<'t>) -> Option<Node<'t>> {
    match binding {
        Binding::Assign(node)
        | Binding::Loop(node)
        | Binding::OuterLoop(node)
        | Binding::With(node)
        | Binding::Function(node)
        | Binding::Unpack { value: node, .. } => Some(*node),
        Binding::Param { .. } | Binding::Import { .. } | Binding::Other => None,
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
