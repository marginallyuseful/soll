use tree_sitter::Node;

use super::analysis::{is_exactly, Analysis, Binding, ScopeRef};
use super::helpers::{returned_part, unpacked_element, HelperCall};
use super::paths::PathEval;
use super::resources::{files_anchor, is_as_file_function, is_files_function};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::PythonSiteClass;

const MAX_DEPTH: usize = 64;

const INSTANCE_NAMES: &[&str] = &["self", "cls"];

const VALUE_FUNCTIONS: &[&[&str]] = &[
    &["str"],
    &["os", "fspath"],
    &["os", "path", "join"],
    &["os", "path", "abspath"],
    &["os", "path", "normpath"],
    &["os", "path", "realpath"],
    &["os", "path", "dirname"],
];

const VALUE_METHODS: &[&str] = &[
    "joinpath",
    "resolve",
    "absolute",
    "as_posix",
    "format",
    "with_name",
    "with_suffix",
];

const VALUE_OPERATORS: &[&str] = &["+", "/", "%"];

#[derive(Clone)]
pub(super) enum Derivation {
    Param { function: String, parameter: String },
    Constant,
    Opaque,
}

impl Derivation {
    fn is_opaque(&self) -> bool {
        matches!(self, Derivation::Opaque)
    }

    fn combine_until_opaque(
        parts: impl IntoIterator<Item = impl FnOnce() -> Derivation>,
    ) -> Derivation {
        let mut derived = Derivation::Constant;
        for part in parts {
            derived = derived.combine(part());
            if derived.is_opaque() {
                break;
            }
        }
        derived
    }

    fn combine(self, other: Derivation) -> Derivation {
        match (self, other) {
            (Derivation::Opaque, _) | (_, Derivation::Opaque) => Derivation::Opaque,
            (param @ Derivation::Param { .. }, _) | (_, param @ Derivation::Param { .. }) => param,
            _ => Derivation::Constant,
        }
    }
}

impl<'t> Analysis<'t> {
    pub(super) fn param_class(
        &self,
        nodes: &[Node<'t>],
        chain: &[ScopeRef<'t>],
    ) -> PythonSiteClass {
        let derivation = Derivation::combine_until_opaque(
            nodes.iter().map(|node| || self.derive(*node, chain, 0)),
        );
        match derivation {
            Derivation::Param {
                function,
                parameter,
            } => PythonSiteClass::Param {
                function,
                parameter,
                prefix: match nodes {
                    [node] => self.path_prefix(*node, chain),
                    _ => None,
                },
            },
            Derivation::Constant | Derivation::Opaque => PythonSiteClass::Unbounded,
        }
    }

    fn derive(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        if depth > MAX_DEPTH {
            return Derivation::Opaque;
        }
        match node.kind() {
            "identifier" => self.derive_name(node, chain, depth),
            "string" => self.derive_all(
                named_children(node)
                    .into_iter()
                    .filter(|part| part.kind() == "interpolation")
                    .filter_map(|part| part.child_by_field_name("expression")),
                chain,
                depth,
            ),
            "integer" | "float" | "true" | "false" | "none" => Derivation::Constant,
            "concatenated_string"
            | "parenthesized_expression"
            | "list"
            | "tuple"
            | "list_splat" => self.derive_all(named_children(node), chain, depth),
            "keyword_argument" => node
                .child_by_field_name("value")
                .map_or(Derivation::Opaque, |value| {
                    self.derive(value, chain, depth + 1)
                }),
            "binary_operator" => self.derive_operator(node, chain, depth),
            "attribute" => self.derive_attribute(node, chain, depth),
            "subscript" => self.derive_parents_item(node, chain, depth),
            "call" => self.derive_call(node, chain, depth),
            _ => Derivation::Opaque,
        }
    }

    fn derive_all(
        &self,
        nodes: impl IntoIterator<Item = Node<'t>>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Derivation {
        Derivation::combine_until_opaque(
            nodes
                .into_iter()
                .map(|node| move || self.derive(node, chain, depth + 1)),
        )
    }

    fn derive_name(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        let name = text(node, self.source);
        if INSTANCE_NAMES.contains(&name) || self.is_reassigned(name) {
            return Derivation::Opaque;
        }
        let Some((found_at, bindings)) = self.lookup(name, chain) else {
            return match name {
                "__file__" => Derivation::Constant,
                _ => Derivation::Opaque,
            };
        };
        let scope = &chain[..=found_at];
        let key = (chain[found_at].node.id(), name, depth);
        self.remembered(&self.derivation_memo, key, || {
            self.evaluate_name(chain[found_at], name, Derivation::Opaque, || {
                Derivation::combine_until_opaque(bindings.iter().map(|binding| {
                    move || {
                        if !self.visit_binding() {
                            return Derivation::Opaque;
                        }
                        match binding {
                            Binding::Param { function } => {
                                self.derive_param(chain[found_at], function, name, depth + 1)
                            }
                            Binding::Unpack { value, index } => {
                                self.derive_unpacked(*value, *index, scope, depth + 1)
                            }
                            Binding::Assign(source)
                            | Binding::Loop(source)
                            | Binding::With(source) => self.derive(*source, scope, depth + 1),
                            Binding::OuterLoop(source) | Binding::Default(source) => {
                                self.derive(*source, &chain[..found_at], depth + 1)
                            }
                            Binding::Function(_)
                            | Binding::Rebound
                            | Binding::Other
                            | Binding::Import { .. } => Derivation::Opaque,
                        }
                    }
                }))
            })
        })
    }

    fn derive_param(
        &self,
        scope: ScopeRef<'t>,
        function: &str,
        name: &str,
        depth: usize,
    ) -> Derivation {
        match self.bound_argument(scope, name) {
            Some(argument) => match argument.value {
                Some(value) => self.at_caller(&argument, || {
                    self.derive(value, &argument.caller, depth + 1)
                }),
                None => Derivation::Opaque,
            },
            None => Derivation::Param {
                function: function.to_string(),
                parameter: name.to_string(),
            },
        }
    }

    fn derive_unpacked(
        &self,
        value: Node<'t>,
        index: usize,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Derivation {
        if let Some(element) = unpacked_element(value, index) {
            return self.derive(element, chain, depth + 1);
        }
        match self.helper_call(value, chain) {
            Some(call) => self.derive_returns(&call, Some(index), depth + 1),
            None => Derivation::Opaque,
        }
    }

    fn derive_returns(
        &self,
        call: &HelperCall<'t>,
        index: Option<usize>,
        depth: usize,
    ) -> Derivation {
        Derivation::combine_until_opaque(call.returns.iter().map(|returned| {
            move || {
                returned_part(*returned, index).map_or(Derivation::Opaque, |part| {
                    self.within(call, || self.derive(part, &call.chain, depth + 1))
                })
            }
        }))
    }

    fn derive_operator(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        let keeps_value = VALUE_OPERATORS
            .iter()
            .any(|operator| self.operator_is(node, operator));
        match (
            keeps_value,
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) {
            (true, Some(left), Some(right)) if self.operator_is(node, "/") => {
                self.derive_join(&[left, right], chain, depth)
            }
            (true, Some(left), Some(right)) => self.derive_all([left, right], chain, depth),
            _ => Derivation::Opaque,
        }
    }

    fn derive_join(&self, parts: &[Node<'t>], chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        let Some((first, rest)) = parts.split_first() else {
            return Derivation::Opaque;
        };
        let mut derived = self.derive(*first, chain, depth + 1);
        for part in rest {
            if derived.is_opaque() {
                break;
            }
            let operand = self.derive(*part, chain, depth + 1);
            if self.is_unknown_operand(*part, chain) {
                return Self::unknown_operand_derivation(operand);
            }
            derived = derived.combine(operand);
        }
        derived
    }

    fn unknown_operand_derivation(operand: Derivation) -> Derivation {
        match operand {
            param @ Derivation::Param { .. } => param,
            Derivation::Constant | Derivation::Opaque => Derivation::Opaque,
        }
    }

    fn derive_attribute(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        if self
            .dotted_names(node)
            .is_some_and(|names| is_exactly(&names, &["sys", "executable"]))
        {
            return Derivation::Constant;
        }
        let is_parent = node
            .child_by_field_name("attribute")
            .is_some_and(|attribute| text(attribute, self.source) == "parent");
        match node.child_by_field_name("object") {
            Some(object) if is_parent => self.derive(object, chain, depth + 1),
            _ => Derivation::Opaque,
        }
    }

    fn derive_parents_item(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Derivation {
        let parents = node
            .child_by_field_name("value")
            .filter(|value| value.kind() == "attribute")
            .filter(|value| {
                value
                    .child_by_field_name("attribute")
                    .is_some_and(|attribute| text(attribute, self.source) == "parents")
            })
            .and_then(|value| value.child_by_field_name("object"));
        let index_is_literal = node
            .child_by_field_name("subscript")
            .is_some_and(|index| index.kind() == "integer");
        match parents {
            Some(object) if index_is_literal => self.derive(object, chain, depth + 1),
            _ => self.derive_param_item(node, chain, depth),
        }
    }

    fn derive_param_item(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Derivation {
        let key_is_literal = node
            .child_by_field_name("subscript")
            .is_some_and(|key| matches!(key.kind(), "integer" | "string"));
        match node.child_by_field_name("value") {
            Some(value) if key_is_literal && value.kind() == "identifier" => {
                match self.derive(value, chain, depth + 1) {
                    param @ Derivation::Param { .. } => param,
                    Derivation::Constant | Derivation::Opaque => Derivation::Opaque,
                }
            }
            _ => Derivation::Opaque,
        }
    }

    fn derive_files_anchor(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Derivation {
        match files_anchor(&Args::of(call, self.source)) {
            Some(anchor) if self.package_directory(anchor, chain) != PathEval::Unknown => {
                Derivation::Constant
            }
            Some(anchor) => self.derive(anchor, chain, depth + 1),
            None => Derivation::Opaque,
        }
    }

    fn derive_call(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Derivation {
        let (Some(function), Some(list)) = (
            node.child_by_field_name("function"),
            node.child_by_field_name("arguments"),
        ) else {
            return Derivation::Opaque;
        };
        if list.kind() != "argument_list" {
            return Derivation::Opaque;
        }
        if let Some(call) = self.helper_call(node, chain) {
            return self.derive_returns(&call, None, depth + 1);
        }
        let arguments = named_children(list);
        if let Some(names) = self.dotted_names(function) {
            if is_files_function(&names) {
                return self.derive_files_anchor(node, chain, depth);
            }
            let keeps_value = self.is_path_constructor(&names)
                || is_as_file_function(&names)
                || VALUE_FUNCTIONS
                    .iter()
                    .any(|expected| is_exactly(&names, expected));
            let joins =
                self.is_path_constructor(&names) || is_exactly(&names, &["os", "path", "join"]);
            if joins
                && arguments
                    .iter()
                    .all(|argument| argument.kind() != "keyword_argument")
            {
                return self.derive_join(&arguments, chain, depth);
            }
            if keeps_value {
                return self.derive_all(arguments, chain, depth);
            }
        }
        let is_value_method = function.kind() == "attribute"
            && function
                .child_by_field_name("attribute")
                .is_some_and(|method| VALUE_METHODS.contains(&text(method, self.source)));
        let is_joinpath = function
            .child_by_field_name("attribute")
            .is_some_and(|method| text(method, self.source) == "joinpath");
        match (is_value_method, function.child_by_field_name("object")) {
            (true, Some(object)) if is_joinpath => self.derive_join(
                &std::iter::once(unwrap_parentheses(object))
                    .chain(arguments)
                    .collect::<Vec<_>>(),
                chain,
                depth,
            ),
            (true, Some(object)) => self.derive_all(
                std::iter::once(unwrap_parentheses(object)).chain(arguments),
                chain,
                depth,
            ),
            _ => Derivation::Opaque,
        }
    }
}
