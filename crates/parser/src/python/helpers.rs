use std::collections::HashMap;

use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeKind, ScopeRef};
use super::syntax::{named_children, text, unwrap_parentheses};

const MAX_FRAMES: usize = 2;

const SPLATS: &[&str] = &["list_splat", "dictionary_splat", "parenthesized_list_splat"];

#[derive(Clone)]
pub(super) struct Frame<'t> {
    function: usize,
    arguments: HashMap<String, Node<'t>>,
    caller: Vec<ScopeRef<'t>>,
}

/// A call of a function that the same file defines.
/// The evaluators read the returned expressions in the scope of the function,
/// with each parameter bound to the argument of this call.
pub(super) struct HelperCall<'t> {
    pub(super) returns: Vec<Node<'t>>,
    pub(super) chain: Vec<ScopeRef<'t>>,
    frame: Frame<'t>,
}

/// The argument that a call in progress gives to a parameter.
/// A missing value is a parameter that takes its default.
pub(super) struct BoundArgument<'t> {
    pub(super) value: Option<Node<'t>>,
    pub(super) caller: Vec<ScopeRef<'t>>,
    level: usize,
}

pub(super) fn unpacked_element(value: Node<'_>, index: usize) -> Option<Node<'_>> {
    let value = unwrap_parentheses(value);
    if !matches!(value.kind(), "tuple" | "expression_list" | "list") {
        return None;
    }
    let items = named_children(value);
    if items.iter().any(|item| SPLATS.contains(&item.kind())) {
        return None;
    }
    items.get(index).copied()
}

pub(super) fn returned_part(returned: Node<'_>, index: Option<usize>) -> Option<Node<'_>> {
    match index {
        None => Some(returned),
        Some(index) => unpacked_element(returned, index),
    }
}

impl<'t> Analysis<'t> {
    pub(super) fn helper_call(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<HelperCall<'t>> {
        let call = unwrap_parentheses(call);
        if call.kind() != "call" || self.frames.borrow().len() >= MAX_FRAMES {
            return None;
        }
        let function = call.child_by_field_name("function")?;
        if function.kind() != "identifier" {
            return None;
        }
        let name = text(function, self.source);
        if self.is_reassigned(name) {
            return None;
        }
        let (found_at, bindings) = self.lookup(name, chain)?;
        let [Binding::Function(definition)] = bindings else {
            return None;
        };
        let definition = *definition;
        let arguments = self.bound_arguments(definition, call.child_by_field_name("arguments")?)?;
        let returns = returned_values(definition.child_by_field_name("body")?)?;
        let mut helper_chain = chain[..=found_at].to_vec();
        helper_chain.push(ScopeRef {
            node: definition,
            kind: ScopeKind::Function,
        });
        Some(HelperCall {
            returns,
            chain: helper_chain,
            frame: Frame {
                function: definition.id(),
                arguments,
                caller: chain.to_vec(),
            },
        })
    }

    pub(super) fn within<R>(&self, call: &HelperCall<'t>, evaluate: impl FnOnce() -> R) -> R {
        self.frames.borrow_mut().push(call.frame.clone());
        let result = evaluate();
        self.frames.borrow_mut().pop();
        result
    }

    pub(super) fn bound_argument(
        &self,
        scope: ScopeRef<'t>,
        name: &str,
    ) -> Option<BoundArgument<'t>> {
        let frames = self.frames.borrow();
        let level = frames
            .iter()
            .rposition(|frame| frame.function == scope.node.id())?;
        let frame = &frames[level];
        Some(BoundArgument {
            value: frame.arguments.get(name).copied(),
            caller: frame.caller.clone(),
            level,
        })
    }

    pub(super) fn at_caller<R>(
        &self,
        argument: &BoundArgument<'t>,
        evaluate: impl FnOnce() -> R,
    ) -> R {
        let hidden = self.frames.borrow_mut().split_off(argument.level);
        let result = evaluate();
        self.frames.borrow_mut().extend(hidden);
        result
    }

    fn bound_arguments(
        &self,
        definition: Node<'t>,
        list: Node<'t>,
    ) -> Option<HashMap<String, Node<'t>>> {
        if list.kind() != "argument_list" {
            return None;
        }
        let positional = self.positional_parameters(definition.child_by_field_name("parameters")?);
        let mut bound = HashMap::new();
        let mut position = 0;
        for argument in named_children(list) {
            match argument.kind() {
                "keyword_argument" => {
                    let name = argument.child_by_field_name("name")?;
                    let value = argument.child_by_field_name("value")?;
                    bound.insert(text(name, self.source).to_string(), value);
                }
                kind if SPLATS.contains(&kind) => return None,
                _ => {
                    bound.insert(positional.get(position)?.clone(), argument);
                    position += 1;
                }
            }
        }
        Some(bound)
    }

    fn positional_parameters(&self, parameters: Node<'t>) -> Vec<String> {
        named_children(parameters)
            .into_iter()
            .map_while(|parameter| {
                let name = match parameter.kind() {
                    "identifier" => Some(parameter),
                    "default_parameter" | "typed_default_parameter" => {
                        parameter.child_by_field_name("name")
                    }
                    "typed_parameter" => named_children(parameter)
                        .into_iter()
                        .next()
                        .filter(|name| name.kind() == "identifier"),
                    _ => None,
                };
                name.map(|name| text(name, self.source).to_string())
            })
            .collect()
    }
}

fn returned_values(body: Node<'_>) -> Option<Vec<Node<'_>>> {
    let mut returns = Vec::new();
    let mut pending = vec![body];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "function_definition" | "class_definition" | "lambda" => continue,
            "yield" => return None,
            "return_statement" => returns.push(named_children(node).into_iter().next()?),
            _ => pending.extend(named_children(node)),
        }
    }
    (!returns.is_empty()).then_some(returns)
}
