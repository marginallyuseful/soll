use std::collections::HashSet;

use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeRef};
use super::paths::PathEval;
use super::syntax::{named_children, text, unwrap_parentheses, Args};

const OPEN_FUNCTIONS: &[&[&str]] = &[&["open"], &["io", "open"], &["codecs", "open"]];

const PROCESS_MODULE_FUNCTIONS: &[&[&str]] = &[
    &["os", "system"],
    &["os", "popen"],
    &["os", "rename"],
    &["os", "renames"],
    &["os", "replace"],
    &["os", "symlink"],
    &["os", "link"],
    &["shutil", "move"],
];

const PROCESS_PREFIXES: &[(&str, &str)] = &[
    ("subprocess", ""),
    ("asyncio", "create_subprocess"),
    ("os", "exec"),
    ("os", "spawn"),
    ("os", "posix_spawn"),
    ("shutil", "copy"),
];

const TEXT_INPUT_PROCESS_CALLS: &[&str] = &["run", "call", "check_call", "check_output", "Popen"];

const PROCESS_TEXT_KEYWORDS: &[&str] = &["input", "env"];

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

const PATH_TEXT_ATTRIBUTES: &[&str] = &["name", "stem", "suffix"];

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

fn is_launch_or_copy(names: &[String]) -> bool {
    let [module, function] = names else {
        return false;
    };
    PROCESS_MODULE_FUNCTIONS
        .iter()
        .any(|expected| expected == &[module.as_str(), function.as_str()])
        || PROCESS_PREFIXES
            .iter()
            .any(|(prefix_module, prefix)| module == prefix_module && function.starts_with(prefix))
}

impl<'t> Analysis<'t> {
    /// Tells if a call has a temporary target and an argument with a path text.
    /// The callee name does not matter, so each write form of a text into a temporary file counts.
    pub(super) fn writes_a_path_text(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        self.temporary_write_values(call, chain)
            .is_some_and(|values| {
                values
                    .into_iter()
                    .any(|value| self.is_path_text(value, chain))
            })
    }

    /// Tells if a call gives a path text to a process on stdin or in its environment.
    /// The process can run that text as a program.
    pub(super) fn sends_a_path_text_to_a_process(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> bool {
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        let args = Args::of(call, self.source);
        let texts: Vec<Node<'t>> = if self.is_text_input_process_call(function) {
            PROCESS_TEXT_KEYWORDS
                .iter()
                .filter_map(|keyword| args.keyword(keyword))
                .collect()
        } else if self.is_stdin_write(function) {
            args.values().collect()
        } else {
            Vec::new()
        };
        texts
            .into_iter()
            .any(|value| self.is_path_text(value, chain))
    }

    fn is_text_input_process_call(&self, function: Node<'t>) -> bool {
        self.dotted_names(function).is_some_and(|names| {
            matches!(names.as_slice(), [module, name] if module == "subprocess" && TEXT_INPUT_PROCESS_CALLS.contains(&name.as_str()))
        })
    }

    fn is_stdin_write(&self, function: Node<'t>) -> bool {
        if function.kind() != "attribute" {
            return false;
        }
        let attribute_name = |node: Node<'t>| {
            node.child_by_field_name("attribute")
                .map(|name| text(name, self.source))
        };
        match attribute_name(function) {
            Some("communicate") => true,
            Some("write") => function
                .child_by_field_name("object")
                .is_some_and(|stream| {
                    stream.kind() == "attribute" && attribute_name(stream) == Some("stdin")
                }),
            _ => false,
        }
    }

    fn temporary_write_values(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<Vec<Node<'t>>> {
        let function = call.child_by_field_name("function")?;
        if self
            .dotted_names(function)
            .is_some_and(|names| is_launch_or_copy(&names))
        {
            return None;
        }
        let callee_values = self.temporary_callee(function, chain, 0);
        let (targets, mut values): (Vec<Node<'t>>, Vec<Node<'t>>) = Args::of(call, self.source)
            .values()
            .partition(|argument| self.is_temporary_target(*argument, chain, 0));
        if callee_values.is_none() && targets.is_empty() {
            return None;
        }
        values.extend(callee_values.unwrap_or_default());
        Some(values)
    }

    fn is_temporary_target(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        self.is_temporary(node, chain, depth) || self.temporary_callee(node, chain, depth).is_some()
    }

    fn temporary_callee(
        &self,
        callee: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<Vec<Node<'t>>> {
        if depth > MAX_DEPTH {
            return Some(Vec::new());
        }
        let callee = unwrap_parentheses(callee);
        match callee.kind() {
            "attribute" => callee
                .child_by_field_name("object")
                .is_some_and(|receiver| self.is_temporary(receiver, chain, depth + 1))
                .then(Vec::new),
            "call" => {
                let inner = self.temporary_callee(
                    callee.child_by_field_name("function")?,
                    chain,
                    depth + 1,
                );
                let (targets, values): (Vec<Node<'t>>, Vec<Node<'t>>) =
                    Args::of(callee, self.source)
                        .values()
                        .partition(|argument| {
                            self.is_temporary_target(*argument, chain, depth + 1)
                        });
                match (inner, targets.is_empty()) {
                    (None, true) => None,
                    (inner, _) => Some(
                        values
                            .into_iter()
                            .chain(inner.unwrap_or_default())
                            .collect(),
                    ),
                }
            }
            "identifier" => match self.lookup(text(callee, self.source), chain)? {
                (found_at, [Binding::Assign(bound)]) => {
                    self.temporary_callee(*bound, &chain[..=found_at], depth + 1)
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn is_temporary(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return true;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "call" => {
                self.is_temporary_open(node, chain)
                    || self.is_temporary_descriptor(node, chain, depth)
                    || self.eval_path(node, chain, 0) == PathEval::External
            }
            "identifier" => {
                self.eval_path(node, chain, 0) == PathEval::External
                    || self.is_temporary_binding(node, chain, depth)
            }
            _ => self.eval_path(node, chain, 0) == PathEval::External,
        }
    }

    fn is_temporary_binding(&self, name: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> bool {
        match self.lookup(text(name, self.source), chain) {
            Some((found_at, [Binding::Assign(value) | Binding::With(value)])) => {
                self.is_temporary(*value, &chain[..=found_at], depth + 1)
            }
            Some((found_at, [Binding::Unpack { value, .. }])) if value.kind() == "call" => {
                self.is_temporary_descriptor(*value, &chain[..=found_at], depth + 1)
            }
            _ => false,
        }
    }

    fn is_temporary_descriptor(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        let Some(names) = call
            .child_by_field_name("function")
            .and_then(|callee| self.dotted_names(callee))
        else {
            return false;
        };
        let args = Args::of(call, self.source);
        match names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["tempfile", "mkstemp"] => true,
            ["os", "open"] => args
                .get(0, "path")
                .is_some_and(|path| self.eval_path(path, chain, 0) == PathEval::External),
            ["os", "fdopen"] => args
                .get(0, "fd")
                .is_some_and(|descriptor| self.is_temporary(descriptor, chain, depth + 1)),
            _ => false,
        }
    }

    fn is_temporary_open(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let Some(callee) = call.child_by_field_name("function") else {
            return false;
        };
        let args = Args::of(call, self.source);
        let is_open_function = self
            .dotted_names(callee)
            .is_some_and(|names| OPEN_FUNCTIONS.iter().any(|open| names == *open));
        let (target, mode) = match callee.kind() {
            _ if is_open_function => (
                args.get(0, "file").or_else(|| args.get(0, "filename")),
                args.get(1, "mode"),
            ),
            "attribute"
                if callee
                    .child_by_field_name("attribute")
                    .is_some_and(|name| text(name, self.source) == "open") =>
            {
                (callee.child_by_field_name("object"), args.get(0, "mode"))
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
            return true;
        }
        let node = unwrap_parentheses(node);
        if self.eval_path(node, chain, 0) == PathEval::External {
            return false;
        }
        if self.is_text_part_of_a_temporary_path(node, chain) {
            return true;
        }
        let derived = |part: Option<Node<'t>>, visited: &mut HashSet<usize>| {
            part.is_some_and(|part| self.is_path_derived(part, chain, depth + 1, visited))
        };
        match node.kind() {
            "identifier" => self.is_path_derived_name(node, chain, depth, visited),
            "string" | "concatenated_string" | "interpolation" => named_children(node)
                .into_iter()
                .any(|part| self.is_path_derived(part, chain, depth, visited)),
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
            "conditional_expression" | "boolean_operator" | "not_operator" | "await" => {
                named_children(node)
                    .into_iter()
                    .any(|part| derived(Some(part), visited))
            }
            "call" => self.is_path_call(node, chain, depth, visited),
            _ => false,
        }
    }

    fn is_text_part_of_a_temporary_path(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        node.kind() == "attribute"
            && node
                .child_by_field_name("attribute")
                .is_some_and(|name| PATH_TEXT_ATTRIBUTES.contains(&text(name, self.source)))
            && node
                .child_by_field_name("object")
                .is_some_and(|object| self.eval_path(object, chain, 0) == PathEval::External)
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
            Binding::Assign(value) | Binding::With(value) | Binding::Default(value) => {
                visited.insert(value.id())
                    && self.is_path_derived(*value, scope, depth + 1, visited)
            }
            Binding::Rebound | Binding::Unpack { .. } => true,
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
