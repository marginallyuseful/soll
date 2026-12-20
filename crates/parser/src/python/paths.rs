use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, Analysis, Binding, ScopeRef};
use super::helpers::{returned_part, unpacked_element, HelperCall};
use super::resources::{files_anchor, is_as_file_function, is_files_function};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::{PythonPathAnchor, PythonPathBase};

const MAX_DEPTH: usize = 24;

const BASE_KEEPING_METHODS: &[&str] = &[
    "with_name",
    "with_suffix",
    "resolve",
    "absolute",
    "as_posix",
    "mktemp",
    "getbasetemp",
];
const BASE_KEEPING_ATTRIBUTES: &[&str] = &["parent", "parents"];
const TEMPORARY_NAMES: &[&str] = &["tmp_path", "tmpdir", "tmp_path_factory", "tmpdir_factory"];

const PATH_CONSTRUCTORS: &[&str] = &["Path", "PurePath", "PosixPath", "PurePosixPath"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PathValue {
    pub(super) anchor: PythonPathAnchor,
    segments: Vec<String>,
    absolute: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PathEval {
    Repo(PathValue),
    External,
    Unknown,
}

enum Operand {
    Known(PathEval),
    RelativeComputed,
}

enum TextPiece<'t> {
    Text(String),
    Expression(Node<'t>),
    Opaque,
}

impl From<PathEval> for Operand {
    fn from(value: PathEval) -> Self {
        Operand::Known(value)
    }
}

fn cannot_start_an_absolute_path(prefix: &str) -> bool {
    let mut characters = prefix.chars();
    let starts_a_drive = matches!(
        (characters.next(), characters.next()),
        (Some(letter), None | Some(':')) if letter.is_ascii_alphabetic()
    );
    !prefix.is_empty() && !prefix.starts_with(['/', '\\']) && !starts_a_drive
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
            absolute: false,
        }
    }

    fn made_absolute(mut self) -> Self {
        self.absolute = true;
        self
    }

    /// Tells if a join base, a `cwd=` keyword, a shell `cd` or `under` can re-anchor the value.
    /// Only a value at the Cwd anchor without the absolute flag is proven relative.
    pub(super) fn is_proven_relative(&self) -> bool {
        !self.absolute && self.anchor == PythonPathAnchor::Cwd
    }

    fn replaces_a_join_base(&self) -> bool {
        !self.is_proven_relative()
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

    pub(super) fn with_suffix(mut self, suffix: &str) -> Option<PathValue> {
        if suffix.is_empty() || suffix.starts_with('/') {
            return Some(self.joined(suffix));
        }
        let (name, rest) = suffix.split_once('/').unwrap_or((suffix, ""));
        let last = self.segments.last_mut().filter(|last| *last != "..")?;
        last.push_str(name);
        Some(self.joined(rest))
    }

    pub(super) fn under(self, directory: PathValue) -> PathValue {
        match self.is_proven_relative() {
            true => directory.joined(&self.relative_path()),
            false => self,
        }
    }

    pub(super) fn is_directory_of_the_file_or_an_ancestor(&self) -> bool {
        matches!(
            self.anchor,
            PythonPathAnchor::FileDir | PythonPathAnchor::Cwd
        ) && self.segments.iter().all(|segment| segment == "..")
    }

    pub(super) fn is_the_working_directory(&self) -> bool {
        self.anchor == PythonPathAnchor::Cwd && self.segments.is_empty()
    }

    pub(super) fn base(&self) -> PythonPathBase {
        PythonPathBase {
            anchor: self.anchor.clone(),
            path: self.relative_path(),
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
            "binary_operator" if self.operator_is(node, "+") => self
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
                _ => PathEval::Unknown,
            };
        };
        if let Some(active) = self.active_element(name, bindings) {
            let scope = &chain[..found_at + usize::from(!active.outer)];
            return self.eval_path(active.element, scope, depth + 1);
        }
        let scope = &chain[..=found_at];
        let key = (chain[found_at].node.id(), name, depth);
        self.remembered(&self.path_memo, key, || {
            self.evaluate_name(chain[found_at], name, PathEval::Unknown, || {
                let mut results = Vec::new();
                for binding in bindings {
                    if !self.visit_binding() {
                        return PathEval::Unknown;
                    }
                    let result = match binding {
                        Binding::Assign(value) | Binding::With(value) => {
                            self.eval_path(*value, scope, depth + 1)
                        }
                        Binding::Unpack { value, index } => {
                            self.eval_unpacked(*value, *index, scope, depth + 1)
                        }
                        Binding::Param { .. } => self.eval_param(chain[found_at], name, depth + 1),
                        Binding::Default(value) => {
                            self.eval_path(*value, &chain[..found_at], depth + 1)
                        }
                        _ => PathEval::Unknown,
                    };
                    let decides_an_unknown = bindings.len() > 1 && result != PathEval::External;
                    results.push(result);
                    if decides_an_unknown {
                        break;
                    }
                }
                if results.iter().all(|result| *result == PathEval::External) {
                    return PathEval::External;
                }
                match (bindings.len(), results.pop()) {
                    (1, Some(single)) => single,
                    _ => PathEval::Unknown,
                }
            })
        })
    }

    fn eval_param(&self, function: ScopeRef<'t>, name: &str, depth: usize) -> PathEval {
        if self.is_temporary_parameter(function.node, name) {
            return PathEval::External;
        }
        match self.bound_argument(function, name) {
            Some(argument) => match argument.value {
                Some(value) => self.at_caller(&argument, || {
                    self.eval_path(value, &argument.caller, depth + 1)
                }),
                None => PathEval::Unknown,
            },
            None if TEMPORARY_NAMES.contains(&name) && self.requests_fixtures(function.node) => {
                self.record_temp_param_use(name);
                PathEval::External
            }
            None => PathEval::Unknown,
        }
    }

    fn eval_unpacked(
        &self,
        value: Node<'t>,
        index: usize,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> PathEval {
        if let Some(element) = unpacked_element(value, index) {
            return self.eval_path(element, chain, depth + 1);
        }
        if let Some(call) = self.helper_call(value, chain) {
            return self.eval_returns(&call, Some(index), depth + 1);
        }
        let is_call = unwrap_parentheses(value).kind() == "call";
        match is_call && self.eval_path(value, chain, depth + 1) == PathEval::External {
            true => PathEval::External,
            false => PathEval::Unknown,
        }
    }

    fn eval_returns(&self, call: &HelperCall<'t>, index: Option<usize>, depth: usize) -> PathEval {
        let mut results = call.returns.iter().map(|returned| {
            returned_part(*returned, index).map_or(PathEval::Unknown, |part| {
                self.within(call, || self.eval_path(part, &call.chain, depth + 1))
            })
        });
        let first = results.next().unwrap_or(PathEval::Unknown);
        match results.all(|result| result == first) {
            true => first,
            false => PathEval::Unknown,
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
                return PathEval::Repo(PathValue::new(module.anchor()));
            }
        }
        if self.is_temporary_record(object, chain, depth) {
            return PathEval::External;
        }
        match self.eval_path(object, chain, depth + 1) {
            PathEval::External
                if BASE_KEEPING_ATTRIBUTES.contains(&text(attribute, self.source)) =>
            {
                PathEval::External
            }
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
        let right = self.eval_operand(right, chain, depth + 1);
        self.join_values(left, std::iter::once(right))
    }

    fn eval_operand(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Operand {
        match self.eval_path(node, chain, depth) {
            PathEval::Unknown if self.has_relative_literal_prefix(node, chain) => {
                Operand::RelativeComputed
            }
            other => Operand::Known(other),
        }
    }

    /// Tells if a join operand evaluates to Unknown, so that the operand decides the site class.
    pub(super) fn is_unknown_operand(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        matches!(
            self.eval_operand(node, chain, 0),
            Operand::Known(PathEval::Unknown)
        )
    }

    fn has_relative_literal_prefix(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        self.string_prefix(node, chain, 0)
            .is_some_and(|prefix| cannot_start_an_absolute_path(&prefix))
    }

    fn join_values(&self, first: PathEval, rest: impl Iterator<Item = Operand>) -> PathEval {
        rest.fold(first, |result, next| match (result, next) {
            (PathEval::External, Operand::RelativeComputed) => PathEval::External,
            (_, Operand::RelativeComputed) => PathEval::Unknown,
            (result, Operand::Known(next)) => Self::join_known(result, next),
        })
    }

    fn join_known(result: PathEval, next: PathEval) -> PathEval {
        match (result, next) {
            (_, PathEval::External) => PathEval::External,
            (_, PathEval::Repo(part)) if part.replaces_a_join_base() => PathEval::Repo(part),
            (_, PathEval::Unknown) => PathEval::Unknown,
            (PathEval::External, PathEval::Repo(_)) => PathEval::External,
            (PathEval::Repo(base), PathEval::Repo(part)) => {
                PathEval::Repo(base.joined(&part.segments.join("/")))
            }
            (PathEval::Unknown, PathEval::Repo(_)) => PathEval::Unknown,
        }
    }

    fn eval_call(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> PathEval {
        let Some(function) = node.child_by_field_name("function") else {
            return PathEval::Unknown;
        };
        if let Some(call) = self.helper_call(node, chain) {
            return self.eval_returns(&call, None, depth + 1);
        }
        let args = Args::of(node, self.source);
        let operands = |skip: usize| -> Vec<Operand> {
            (skip..args.positional_count())
                .filter_map(|index| args.get(index, ""))
                .map(|operand| self.eval_operand(operand, chain, depth + 1))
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
                let first = match parts.next() {
                    Some(Operand::Known(first)) => first,
                    Some(Operand::RelativeComputed) => PathEval::Unknown,
                    None => PathEval::Repo(PathValue::new(PythonPathAnchor::Cwd)),
                };
                return self.join_values(first, parts);
            }
            if is_files_function(&names) {
                return match files_anchor(&args) {
                    Some(anchor) if !args.opaque => self.package_directory(anchor, chain),
                    _ => PathEval::Unknown,
                };
            }
            if is_as_file_function(&names) {
                return self.single_operand(&args, chain, depth, |value| value);
            }
            if ends_with(&names, &["path", "dirname"]) {
                return self.single_operand(&args, chain, depth, |value| value.parent(1));
            }
            if self.is_working_directory_call(&names)
                && !args.opaque
                && args.positional_count() == 0
            {
                return PathEval::Repo(PathValue::new(PythonPathAnchor::Cwd).made_absolute());
            }
            if ends_with(&names, &["path", "abspath"]) || ends_with(&names, &["path", "realpath"]) {
                return self.single_operand(&args, chain, depth, PathValue::made_absolute);
            }
            if ends_with(&names, &["path", "normpath"]) {
                return self.single_operand(&args, chain, depth, |value| value);
            }
            if is_exactly(&names, &["str"]) || ends_with(&names, &["os", "fspath"]) {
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
            (_, "symlink_to" | "hardlink_to") => PathEval::Unknown,
            (base, "joinpath") if !args.opaque => self.join_values(base, operands(0).into_iter()),
            (PathEval::External, "join") if !args.opaque => {
                self.join_values(PathEval::External, operands(0).into_iter())
            }
            (PathEval::External, method) if BASE_KEEPING_METHODS.contains(&method) => {
                PathEval::External
            }
            (PathEval::Repo(value), "resolve" | "absolute") => {
                PathEval::Repo(value.made_absolute())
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

    fn is_working_directory_call(&self, names: &[String]) -> bool {
        match names.split_last() {
            Some((last, receiver)) if last == "cwd" => self.is_path_constructor(receiver),
            Some((last, receiver)) if last == "getcwd" => is_exactly(receiver, &["os"]),
            _ => false,
        }
    }

    pub(super) fn is_path_like(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        if depth > MAX_DEPTH {
            return true;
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
                if self.dotted_names(function).is_some_and(|names| {
                    self.is_path_constructor(&names) || is_files_function(&names)
                }) {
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
            return true;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "call" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return false;
                };
                let is_files = self
                    .dotted_names(function)
                    .is_some_and(|names| is_files_function(&names));
                is_files || self.is_resources_files(function, chain, depth + 1)
            }
            "attribute" => node
                .child_by_field_name("object")
                .is_some_and(|object| self.is_resources_files(object, chain, depth + 1)),
            "binary_operator" if self.operator_is(node, "/") => node
                .child_by_field_name("left")
                .is_some_and(|left| self.is_resources_files(left, chain, depth + 1)),
            "identifier" => self
                .single_assignment(node, chain)
                .is_some_and(|(found_at, value)| {
                    self.is_resources_files(value, &chain[..=found_at], depth + 1)
                }),
            _ => false,
        }
    }

    pub(super) fn exec_source_path(
        &self,
        source: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(Node<'t>, Node<'t>)> {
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
            "read" => self.opened_file(object, chain),
            _ => None,
        }
    }

    fn opened_file(
        &self,
        object: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(Node<'t>, Node<'t>)> {
        let opened = match object.kind() {
            "call" => object,
            "identifier" => {
                let name = text(object, self.source);
                if self.is_reassigned(name) {
                    return None;
                }
                match self.lookup(name, chain)?.1 {
                    [Binding::With(context)] => unwrap_parentheses(*context),
                    _ => return None,
                }
            }
            _ => return None,
        };
        if opened.kind() != "call" {
            return None;
        }
        let function = opened.child_by_field_name("function")?;
        if !is_exactly(&self.dotted_names(function)?, &["open"]) {
            return None;
        }
        let path = named_children(opened.child_by_field_name("arguments")?)
            .into_iter()
            .next()?;
        Some((opened, path))
    }

    pub(super) fn package_resource_path(
        &self,
        package: Node<'t>,
        resource: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> PathEval {
        let directory = self.package_directory(package, chain);
        let resource = self.eval_path(resource, chain, 1);
        self.join_values(directory, std::iter::once(resource.into()))
    }

    pub(super) fn package_directory(&self, package: Node<'t>, chain: &[ScopeRef<'t>]) -> PathEval {
        let package = unwrap_parentheses(package);
        let is_current_module = package.kind() == "identifier"
            && matches!(text(package, self.source), "__name__" | "__package__");
        let directory = if let Some(module) = self.const_string(package, chain, 0) {
            PathValue::new(PythonPathAnchor::ModuleFile(module)).parent(1)
        } else if is_current_module {
            PathValue::new(PythonPathAnchor::FileDir)
        } else if let Some(module) = self.imported_module(package, chain) {
            PathValue::new(module.anchor()).parent(1)
        } else {
            return PathEval::Unknown;
        };
        PathEval::Repo(directory)
    }

    pub(super) fn path_prefix(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<PythonPathBase> {
        self.leading_path(node, chain, 0).map(|value| value.base())
    }

    fn leading_path(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<PathValue> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "identifier" => {
                let (found_at, value) = self.single_assignment(node, chain)?;
                self.leading_path(value, &chain[..=found_at], depth + 1)
            }
            "binary_operator" if self.operator_is(node, "/") => {
                let left = node.child_by_field_name("left")?;
                self.leading_operands(&[left], chain, depth)
            }
            "call" => self.leading_path_of_call(node, chain, depth),
            "string" | "concatenated_string" => self.leading_path_of_text(node, chain, depth),
            "binary_operator" if self.operator_is(node, "+") => {
                self.leading_path_of_text(node, chain, depth)
            }
            _ => None,
        }
    }

    fn leading_path_of_text(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<PathValue> {
        let mut pieces = Vec::new();
        self.text_pieces(node, &mut pieces);
        let mut base = None;
        let mut known = String::new();
        for (index, piece) in pieces.into_iter().enumerate() {
            let expression = match piece {
                TextPiece::Text(literal) => {
                    known.push_str(&literal);
                    continue;
                }
                TextPiece::Opaque => break,
                TextPiece::Expression(expression) => expression,
            };
            if let Some(literal) = self.const_string(expression, chain, depth + 1) {
                known.push_str(&literal);
                continue;
            }
            match self.eval_path(expression, chain, depth + 1) {
                PathEval::Repo(value) if index == 0 => base = Some(value),
                _ => break,
            }
        }
        let directory = known.rfind('/').map(|slash| &known[..=slash]);
        match (base, directory) {
            (Some(base), Some(directory)) => base.with_suffix(directory),
            (Some(base), None) => Some(base.parent(1)),
            (None, Some(directory)) => match literal_path(directory) {
                PathEval::Repo(value) => Some(value),
                _ => None,
            },
            (None, None) => None,
        }
    }

    fn text_pieces(&self, node: Node<'t>, pieces: &mut Vec<TextPiece<'t>>) {
        let node = unwrap_parentheses(node);
        match node.kind() {
            "string" => match self.string_literal(node) {
                Some(literal) => pieces.push(TextPiece::Text(literal)),
                None => pieces.extend(self.f_string_pieces(node)),
            },
            "concatenated_string" => {
                for part in named_children(node) {
                    self.text_pieces(part, pieces);
                }
            }
            "binary_operator" if self.operator_is(node, "+") => {
                for side in ["left", "right"] {
                    match node.child_by_field_name(side) {
                        Some(operand) => self.text_pieces(operand, pieces),
                        None => pieces.push(TextPiece::Opaque),
                    }
                }
            }
            _ => pieces.push(TextPiece::Expression(node)),
        }
    }

    fn f_string_pieces(&self, node: Node<'t>) -> Vec<TextPiece<'t>> {
        let parts = named_children(node);
        let start = parts
            .iter()
            .find(|part| part.kind() == "string_start")
            .map(|start| text(*start, self.source).to_ascii_lowercase())
            .unwrap_or_default();
        if start.contains('b') || !start.contains('f') {
            return vec![TextPiece::Opaque];
        }
        let is_raw = start.contains('r');
        parts
            .into_iter()
            .filter_map(|part| match part.kind() {
                "string_start" | "string_end" => None,
                "string_content" => {
                    let content = text(part, self.source);
                    Some(match is_raw || !content.contains('\\') {
                        true => TextPiece::Text(content.to_string()),
                        false => TextPiece::Opaque,
                    })
                }
                "interpolation" => Some(
                    part.child_by_field_name("expression")
                        .map_or(TextPiece::Opaque, TextPiece::Expression),
                ),
                _ => Some(TextPiece::Opaque),
            })
            .collect()
    }

    fn leading_path_of_call(
        &self,
        call: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<PathValue> {
        let function = call.child_by_field_name("function")?;
        let args = Args::of(call, self.source);
        let operands: Vec<Node<'t>> = (0..args.positional_count())
            .filter_map(|index| args.get(index, ""))
            .collect();
        if let Some(names) = self.dotted_names(function) {
            if self.is_path_constructor(&names) || ends_with(&names, &["path", "join"]) {
                return self.leading_operands(&operands, chain, depth);
            }
            let keeps_path = is_exactly(&names, &["str"])
                || ends_with(&names, &["os", "fspath"])
                || ends_with(&names, &["path", "abspath"]);
            if keeps_path {
                return self.leading_path(*operands.first()?, chain, depth + 1);
            }
        }
        if function.kind() != "attribute" {
            return None;
        }
        let object = function.child_by_field_name("object")?;
        match text(function.child_by_field_name("attribute")?, self.source) {
            "joinpath" => {
                let mut parts = vec![object];
                parts.extend(operands);
                self.leading_operands(&parts, chain, depth)
            }
            "resolve" => self.leading_path(object, chain, depth + 1),
            _ => None,
        }
    }

    fn leading_operands(
        &self,
        operands: &[Node<'t>],
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<PathValue> {
        let (first, rest) = operands.split_first()?;
        let mut base = match self.eval_path(*first, chain, depth + 1) {
            PathEval::Repo(value) => value,
            _ => return self.leading_path(*first, chain, depth + 1),
        };
        for operand in rest {
            match self.eval_path(*operand, chain, depth + 1) {
                PathEval::Repo(part) if part.absolute => base = part,
                PathEval::Repo(part) if part.anchor == PythonPathAnchor::Cwd => {
                    base = base.joined(&part.relative_path());
                }
                _ => break,
            }
        }
        Some(base)
    }
}
