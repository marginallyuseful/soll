use std::collections::HashSet;

use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeRef};
use super::paths::PathEval;
use super::syntax::{named_children, text, unwrap_parentheses, Args};

const TEXT_WRITE_METHODS: &[&str] = &["write_text", "write_bytes"];

const FILE_WRITE_METHODS: &[&str] = &["write", "writelines"];

const OPEN_FUNCTIONS: &[&[&str]] = &[&["open"], &["io", "open"], &["codecs", "open"]];

const PATH_CONSTRUCTORS: &[&str] = &[
    "Path",
    "PurePath",
    "PosixPath",
    "WindowsPath",
    "PurePosixPath",
    "PureWindowsPath",
];

const PATH_METHODS: &[&str] = &[
    "joinpath",
    "resolve",
    "absolute",
    "with_name",
    "with_suffix",
    "with_stem",
    "relative_to",
    "as_posix",
];

const CONSTANT_TEXT_PARTS: &[&str] = &[
    "string_start",
    "string_content",
    "string_end",
    "escape_sequence",
    "escape_interpolation",
    "format_specifier",
    "type_conversion",
    "integer",
    "float",
    "true",
    "false",
    "none",
];

const MAX_DEPTH: usize = 24;

impl<'t> Analysis<'t> {
    /// Tells if a call writes a text into a temporary file, and a part of the text comes from a path.
    /// A part counts when it evaluates into the repository, or when a path expression gives it.
    pub(super) fn writes_a_path_text(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        self.temporary_write_values(call, chain)
            .is_some_and(|values| {
                values
                    .into_iter()
                    .any(|value| self.is_path_text(value, chain))
            })
    }

    fn temporary_write_values(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<Vec<Node<'t>>> {
        let function = call.child_by_field_name("function")?;
        let args = Args::of(call, self.source);
        match function.kind() {
            "attribute" => self.method_write_values(function, args.values().collect(), chain),
            "identifier" if text(function, self.source) == "print" => {
                let file = args.keyword("file")?;
                let printed = (0..args.positional_count()).filter_map(|index| args.get(index, ""));
                self.is_temporary_file(file, chain, 0)
                    .then(|| printed.collect())
            }
            "identifier" => self.alias_write_values(function, &args, chain),
            _ => None,
        }
    }

    fn method_write_values(
        &self,
        method: Node<'t>,
        values: Vec<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) -> Option<Vec<Node<'t>>> {
        let receiver = method.child_by_field_name("object")?;
        let name = text(method.child_by_field_name("attribute")?, self.source);
        let writes_a_temporary_file = if TEXT_WRITE_METHODS.contains(&name) {
            self.eval_path(receiver, chain, 0) == PathEval::External
        } else {
            FILE_WRITE_METHODS.contains(&name) && self.is_temporary_file(receiver, chain, 0)
        };
        writes_a_temporary_file.then_some(values)
    }

    fn alias_write_values(
        &self,
        function: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<Vec<Node<'t>>> {
        let (found_at, [Binding::Assign(bound)]) =
            self.lookup(text(function, self.source), chain)?
        else {
            return None;
        };
        let bound = unwrap_parentheses(*bound);
        let scope = &chain[..=found_at];
        let mut values: Vec<Node<'t>> = args.values().collect();
        match bound.kind() {
            "attribute" => self.method_write_values(bound, values, scope),
            "call" if self.is_partial(bound) => {
                let partial_args = Args::of(bound, self.source);
                let method = unwrap_parentheses(partial_args.get(0, "func")?);
                if method.kind() != "attribute" {
                    return None;
                }
                values.extend(partial_args.values().skip(1));
                self.method_write_values(method, values, scope)
            }
            _ => None,
        }
    }

    fn is_partial(&self, call: Node<'t>) -> bool {
        call.child_by_field_name("function")
            .and_then(|callee| self.dotted_names(callee))
            .is_some_and(|names| names.last().is_some_and(|name| name == "partial"))
    }

    fn is_temporary_file(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "call" => self.is_temporary_open(node, chain),
            "identifier" => match self.lookup(text(node, self.source), chain) {
                Some((found_at, [Binding::Assign(value) | Binding::With(value)])) => {
                    self.is_temporary_file(*value, &chain[..=found_at], depth + 1)
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn is_temporary_open(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let Some(callee) = call.child_by_field_name("function") else {
            return false;
        };
        let args = Args::of(call, self.source);
        let (target, mode) = match callee.kind() {
            "attribute"
                if callee
                    .child_by_field_name("attribute")
                    .is_some_and(|name| text(name, self.source) == "open") =>
            {
                (callee.child_by_field_name("object"), args.get(0, "mode"))
            }
            _ if self
                .dotted_names(callee)
                .is_some_and(|names| OPEN_FUNCTIONS.iter().any(|open| names == *open)) =>
            {
                (args.get(0, "file"), args.get(1, "mode"))
            }
            _ => return false,
        };
        let Some(mode) = mode else {
            return false;
        };
        let writes = self
            .const_string(mode, chain, 0)
            .is_none_or(|mode| mode.contains(['w', 'a', 'x', '+']));
        writes
            && target.is_some_and(|target| self.eval_path(target, chain, 0) == PathEval::External)
    }

    fn is_path_text(&self, value: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let mut visited = HashSet::new();
        let mut pending = vec![value];
        while let Some(node) = pending.pop() {
            if CONSTANT_TEXT_PARTS.contains(&node.kind())
                || self.const_string(node, chain, 0).is_some()
            {
                continue;
            }
            match node.kind() {
                "string" | "concatenated_string" | "interpolation" => {
                    pending.extend(named_children(node));
                    continue;
                }
                "keyword_argument" => {
                    pending.extend(node.child_by_field_name("value"));
                    continue;
                }
                _ => {}
            }
            match self.eval_path(node, chain, 0) {
                PathEval::External => {}
                PathEval::Repo(_) => return true,
                PathEval::Unknown if self.is_path_derived(node, chain, 0, &mut visited) => {
                    return true
                }
                PathEval::Unknown if node.kind() == "attribute" => {
                    pending.extend(node.child_by_field_name("object"));
                }
                PathEval::Unknown => pending.extend(named_children(node)),
            }
        }
        false
    }

    fn is_path_derived(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
        visited: &mut HashSet<usize>,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let node = unwrap_parentheses(node);
        let derived = |part: Option<Node<'t>>, visited: &mut HashSet<usize>| {
            part.is_some_and(|part| self.is_path_derived(part, chain, depth + 1, visited))
        };
        match node.kind() {
            "identifier" => self.is_path_derived_name(node, chain, depth, visited),
            "binary_operator" if self.operator_is(node, "/") => {
                let (left, right) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                );
                let has_a_text_operand = [left, right]
                    .into_iter()
                    .flatten()
                    .any(|operand| self.const_string(operand, chain, 0).is_some());
                has_a_text_operand || derived(left, visited) || derived(right, visited)
            }
            "binary_operator" => {
                derived(node.child_by_field_name("left"), visited)
                    || derived(node.child_by_field_name("right"), visited)
            }
            "attribute" => derived(node.child_by_field_name("object"), visited),
            "subscript" => derived(node.child_by_field_name("value"), visited),
            "conditional_expression" => named_children(node)
                .into_iter()
                .any(|part| derived(Some(part), visited)),
            "call" => self.is_path_call(node, chain, depth, visited),
            _ => false,
        }
    }

    fn is_path_derived_name(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
        visited: &mut HashSet<usize>,
    ) -> bool {
        let name = text(node, self.source);
        let Some((found_at, bindings)) = self.lookup(name, chain) else {
            return name == "__file__";
        };
        let scope = &chain[..=found_at];
        bindings.iter().any(|binding| match binding {
            Binding::Assign(value) | Binding::With(value) => {
                visited.insert(value.id())
                    && self.is_path_derived(*value, scope, depth + 1, visited)
            }
            _ => false,
        })
    }

    fn is_path_call(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
        visited: &mut HashSet<usize>,
    ) -> bool {
        let Some(callee) = call.child_by_field_name("function") else {
            return false;
        };
        let names = self.dotted_names(callee).unwrap_or_default();
        let is_path_function = names.starts_with(&["os".to_string(), "path".to_string()])
            || names
                .last()
                .is_some_and(|name| PATH_CONSTRUCTORS.contains(&name.as_str()));
        let is_path_method = callee.kind() == "attribute"
            && callee
                .child_by_field_name("attribute")
                .is_some_and(|name| PATH_METHODS.contains(&text(name, self.source)));
        is_path_function
            || is_path_method
            || (callee.kind() == "attribute"
                && callee
                    .child_by_field_name("object")
                    .is_some_and(|object| self.is_path_derived(object, chain, depth + 1, visited)))
            || Args::of(call, self.source)
                .values()
                .any(|argument| self.is_path_derived(argument, chain, depth + 1, visited))
    }
}
