use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, Analysis, Binding, ScopeRef};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::PythonPathAnchor;

const MAX_DEPTH: usize = 24;

const TEMPORARY_NAMES: &[&str] = &["tmp_path", "tmpdir", "tmp_path_factory", "tmpdir_factory"];

const PATH_CONSTRUCTORS: &[&str] = &["Path", "PurePath", "PosixPath", "PurePosixPath"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PathValue {
    pub(super) anchor: PythonPathAnchor,
    segments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PathEval {
    Repo(PathValue),
    External,
    Unknown,
}

impl PathEval {
    pub(super) fn without_wildcards(self) -> Self {
        match self {
            PathEval::Repo(value) => PathEval::Repo(value.without_wildcards()),
            other => other,
        }
    }
}

impl PathValue {
    fn new(anchor: PythonPathAnchor) -> Self {
        Self {
            anchor,
            segments: Vec::new(),
        }
    }

    fn joined(mut self, relative: &str) -> Self {
        for segment in relative.split('/') {
            match segment {
                "" | "." => {}
                ".." => self = self.parent(1),
                other => self.segments.push(other.to_string()),
            }
        }
        self
    }

    fn parent(mut self, levels: usize) -> Self {
        for _ in 0..levels {
            match self.segments.last() {
                Some(last) if last != ".." => {
                    self.segments.pop();
                }
                _ => self.segments.push("..".to_string()),
            }
        }
        self
    }

    fn without_wildcards(mut self) -> Self {
        if let Some(position) = self
            .segments
            .iter()
            .position(|segment| segment.contains(['*', '?', '[']))
        {
            self.segments.truncate(position);
        }
        self
    }

    pub(super) fn relative_path(&self) -> String {
        if self.segments.is_empty() {
            ".".to_string()
        } else {
            self.segments.join("/")
        }
    }
}

pub(super) fn literal_path(literal: &str) -> PathEval {
    let is_absolute = literal.starts_with('/')
        || literal.starts_with('~')
        || literal.contains("://")
        || literal.as_bytes().get(1) == Some(&b':');
    if is_absolute {
        PathEval::External
    } else {
        PathEval::Repo(PathValue::new(PythonPathAnchor::Cwd).joined(literal))
    }
}

impl<'t> Analysis<'t> {
    pub(super) fn eval_path(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> PathEval {
        if depth > MAX_DEPTH {
            return PathEval::Unknown;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "string" | "concatenated_string" => self
                .const_string(node, chain, depth + 1)
                .map_or(PathEval::Unknown, |literal| literal_path(&literal)),
            "identifier" => self.eval_name(node, chain, depth),
            "attribute" => self.eval_attribute(node, chain, depth),
            "subscript" => self.eval_parents(node, chain, depth),
            "binary_operator" if self.operator_is(node, "/") => {
                self.eval_division(node, chain, depth)
            }
            "call" => self.eval_call(node, chain, depth),
            _ => PathEval::Unknown,
        }
    }

    fn eval_name(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let name = text(node, self.source);
        if self.is_reassigned(name) {
            return PathEval::Unknown;
        }
        let Some((found_at, bindings)) = self.lookup(name, chain) else {
            return match name {
                "__file__" => PathEval::Repo(
                    PathValue::new(PythonPathAnchor::FileDir).joined(&self.file_name),
                ),
                _ if TEMPORARY_NAMES.contains(&name) => PathEval::External,
                _ => PathEval::Unknown,
            };
        };
        let scope = &chain[..=found_at];
        let results: Vec<PathEval> = bindings
            .iter()
            .map(|binding| match binding {
                Binding::Assign(value) | Binding::With(value) => {
                    self.eval_path(*value, scope, depth + 1)
                }
                Binding::Param { .. } if TEMPORARY_NAMES.contains(&name) => PathEval::External,
                _ => PathEval::Unknown,
            })
            .collect();
        if results.iter().all(|result| *result == PathEval::External) {
            return PathEval::External;
        }
        match results.as_slice() {
            [single] => single.clone(),
            _ => PathEval::Unknown,
        }
    }

    fn eval_attribute(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let (Some(object), Some(attribute)) = (
            node.child_by_field_name("object"),
            node.child_by_field_name("attribute"),
        ) else {
            return PathEval::Unknown;
        };
        if text(attribute, self.source) == "__file__" {
            if let Some(module) = self.imported_module(object, chain) {
                return PathEval::Repo(PathValue::new(PythonPathAnchor::ModuleFile(module)));
            }
        }
        match self.eval_path(object, chain, depth + 1) {
            PathEval::External => PathEval::External,
            PathEval::Repo(value) if text(attribute, self.source) == "parent" => {
                PathEval::Repo(value.parent(1))
            }
            _ => PathEval::Unknown,
        }
    }

    fn eval_parents(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let (Some(value), Some(index)) = (
            node.child_by_field_name("value"),
            node.child_by_field_name("subscript"),
        ) else {
            return PathEval::Unknown;
        };
        if value.kind() != "attribute" {
            return PathEval::Unknown;
        }
        let (Some(object), Some(attribute)) = (
            value.child_by_field_name("object"),
            value.child_by_field_name("attribute"),
        ) else {
            return PathEval::Unknown;
        };
        if text(attribute, self.source) != "parents" {
            return PathEval::Unknown;
        }
        match self.eval_path(object, chain, depth + 1) {
            PathEval::External => PathEval::External,
            PathEval::Repo(path) if index.kind() == "integer" => {
                match text(index, self.source).parse::<usize>() {
                    Ok(level) => PathEval::Repo(path.parent(level + 1)),
                    Err(_) => PathEval::Unknown,
                }
            }
            _ => PathEval::Unknown,
        }
    }

    fn eval_division(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return PathEval::Unknown;
        };
        let left = self.eval_path(left, chain, depth + 1);
        let right = self.eval_path(right, chain, depth + 1);
        self.join_values(left, std::iter::once(right))
    }

    fn join_values(&self, first: PathEval, rest: impl Iterator<Item = PathEval>) -> PathEval {
        let mut result = first;
        for next in rest {
            result = match (result, next) {
                (PathEval::External, _) | (_, PathEval::External) => PathEval::External,
                (PathEval::Repo(base), PathEval::Repo(part))
                    if part.anchor == PythonPathAnchor::Cwd =>
                {
                    PathEval::Repo(base.joined(&part.segments.join("/")))
                }
                _ => return PathEval::Unknown,
            };
        }
        result
    }

    fn eval_call(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let Some(function) = node.child_by_field_name("function") else {
            return PathEval::Unknown;
        };
        let args = Args::of(node, self.source);
        let operands = |skip: usize| -> Vec<PathEval> {
            (skip..args.positional_count())
                .filter_map(|index| args.get(index, ""))
                .map(|operand| self.eval_path(operand, chain, depth + 1))
                .collect()
        };
        if let Some(names) = self.dotted_names(function) {
            if names.first().is_some_and(|root| root == "tempfile") {
                return PathEval::External;
            }
            if self.is_path_constructor(&names) || ends_with(&names, &["path", "join"]) {
                if args.opaque {
                    return PathEval::Unknown;
                }
                let mut parts = operands(0).into_iter();
                let first = parts
                    .next()
                    .unwrap_or_else(|| PathEval::Repo(PathValue::new(PythonPathAnchor::Cwd)));
                return self.join_values(first, parts);
            }
            if ends_with(&names, &["path", "dirname"]) {
                return self.single_operand(&args, chain, depth, |value| value.parent(1));
            }
            if ends_with(&names, &["path", "abspath"])
                || is_exactly(&names, &["str"])
                || ends_with(&names, &["os", "fspath"])
            {
                return self.single_operand(&args, chain, depth, |value| value);
            }
        }
        if function.kind() != "attribute" {
            return PathEval::Unknown;
        }
        let (Some(object), Some(method)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return PathEval::Unknown;
        };
        match (
            self.eval_path(object, chain, depth + 1),
            text(method, self.source),
        ) {
            (PathEval::External, _) => PathEval::External,
            (PathEval::Repo(value), "resolve") => PathEval::Repo(value),
            (base @ PathEval::Repo(_), "joinpath") if !args.opaque => {
                self.join_values(base, operands(0).into_iter())
            }
            _ => PathEval::Unknown,
        }
    }

    fn single_operand(
        &self,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
        apply: impl Fn(PathValue) -> PathValue,
    ) -> PathEval {
        match args.get(0, "") {
            Some(operand) if !args.opaque => match self.eval_path(operand, chain, depth + 1) {
                PathEval::Repo(value) => PathEval::Repo(apply(value)),
                other => other,
            },
            _ => PathEval::Unknown,
        }
    }

    pub(super) fn is_path_constructor(&self, names: &[String]) -> bool {
        let Some(last) = names.last() else {
            return false;
        };
        PATH_CONSTRUCTORS.contains(&last.as_str())
            && (names.len() == 1 || ends_with(names, &["pathlib", last.as_str()]))
    }

    pub(super) fn is_path_like(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "binary_operator" => self.operator_is(node, "/"),
            "attribute" => node
                .child_by_field_name("attribute")
                .is_some_and(|attribute| text(attribute, self.source) == "parent"),
            "subscript" => node.child_by_field_name("value").is_some_and(|value| {
                value.kind() == "attribute"
                    && value
                        .child_by_field_name("attribute")
                        .is_some_and(|attribute| text(attribute, self.source) == "parents")
            }),
            "call" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return false;
                };
                if self
                    .dotted_names(function)
                    .is_some_and(|names| self.is_path_constructor(&names))
                {
                    return true;
                }
                function.kind() == "attribute"
                    && function
                        .child_by_field_name("attribute")
                        .is_some_and(|method| {
                            [
                                "resolve",
                                "joinpath",
                                "with_name",
                                "with_suffix",
                                "expanduser",
                                "absolute",
                            ]
                            .contains(&text(method, self.source))
                        })
                    && function
                        .child_by_field_name("object")
                        .is_some_and(|object| self.is_path_like(object, chain, depth + 1))
            }
            "identifier" => self
                .single_assignment(node, chain)
                .is_some_and(|(found_at, value)| {
                    self.is_path_like(value, &chain[..=found_at], depth + 1)
                }),
            _ => false,
        }
    }

    pub(super) fn is_resources_files(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "call" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return false;
                };
                let is_files = self.dotted_names(function).is_some_and(|names| {
                    ends_with(&names, &["resources", "files"])
                        || ends_with(&names, &["importlib_resources", "files"])
                });
                is_files || self.is_resources_files(function, chain, depth + 1)
            }
            "attribute" => node
                .child_by_field_name("object")
                .is_some_and(|object| self.is_resources_files(object, chain, depth + 1)),
            "identifier" => self
                .single_assignment(node, chain)
                .is_some_and(|(found_at, value)| {
                    self.is_resources_files(value, &chain[..=found_at], depth + 1)
                }),
            _ => false,
        }
    }

    pub(super) fn exec_source_path(&self, source: Node<'t>) -> Option<(Node<'t>, Node<'t>)> {
        let call = unwrap_parentheses(source);
        if call.kind() != "call" {
            return None;
        }
        let function = call.child_by_field_name("function")?;
        if function.kind() != "attribute" {
            return None;
        }
        let object = unwrap_parentheses(function.child_by_field_name("object")?);
        let method = text(function.child_by_field_name("attribute")?, self.source);
        match method {
            "read_text" | "read_bytes" => Some((call, object)),
            "read" if object.kind() == "call" => {
                let opened = object.child_by_field_name("function")?;
                if !is_exactly(&self.dotted_names(opened)?, &["open"]) {
                    return None;
                }
                let path = named_children(object.child_by_field_name("arguments")?)
                    .into_iter()
                    .next()?;
                Some((object, path))
            }
            _ => None,
        }
    }
}
