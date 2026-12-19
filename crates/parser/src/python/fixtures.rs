use std::collections::{BTreeMap, HashSet};

use soll_core::Annotations;
use tree_sitter::Node;

use super::analysis::{is_exactly, Analysis, Binding, ScopeKind, ScopeRef};
use super::paths::PathEval;
use super::syntax::{is_comprehension, named_children, text, unwrap_parentheses, Args};
use super::{
    PythonFixtureValue, PythonSiteClass, PYTHON_COMPUTED_FIXTURE_NAMES, PYTHON_FIXTURES,
    PYTHON_PARAMETRIZED,
};

const FIXTURE_DECORATORS: &[&str] = &["fixture", "yield_fixture"];

const LINK_METHODS: &[&str] = &["symlink_to", "hardlink_to"];

const LINK_FUNCTIONS: &[&[&str]] = &[&["os", "symlink"], &["os", "link"]];

const NESTED_SCOPES: &[&str] = &["function_definition", "lambda", "class_definition"];

/// The fixture definitions and parametrize names of one file.
/// The taint step joins them over all files to decide on [`PythonSiteClass::FixtureParam`] sites.
pub(super) struct FixtureFacts {
    definitions: BTreeMap<String, Vec<(usize, PythonFixtureValue)>>,
    parametrized: Vec<String>,
    computed_names: bool,
}

impl FixtureFacts {
    pub(super) fn annotate(self, annotations: &mut Annotations) {
        if !self.definitions.is_empty() {
            let encoded: BTreeMap<String, Vec<String>> = self
                .definitions
                .into_iter()
                .map(|(name, mut values)| {
                    values.sort_by_key(|(start, _)| *start);
                    (
                        name,
                        values.iter().map(|(_, value)| value.encode()).collect(),
                    )
                })
                .collect();
            annotations.set(&PYTHON_FIXTURES, &encoded);
        }
        if !self.parametrized.is_empty() {
            annotations.set(&PYTHON_PARAMETRIZED, &self.parametrized);
        }
        if self.computed_names {
            annotations.set(&PYTHON_COMPUTED_FIXTURE_NAMES, &true);
        }
    }
}

const KNOWN_PATH_FUNCTIONS: &[&str] = &[
    "str",
    "repr",
    "Path",
    "PurePath",
    "PosixPath",
    "open",
    "print",
    "len",
    "list",
    "dict",
    "tuple",
    "set",
    "sorted",
    "range",
    "enumerate",
    "zip",
    "isinstance",
    "bool",
    "int",
];

const ALLOWED_METHODS: &[&str] = &[
    "mkdir",
    "touch",
    "write_text",
    "write_bytes",
    "joinpath",
    "with_name",
    "with_suffix",
    "resolve",
    "absolute",
];

const ALLOWED_DOTTED_FUNCTIONS: &[&[&str]] = &[&["os", "makedirs"], &["os", "fspath"]];

const NAMESPACE_FUNCTIONS: &[&str] = &["vars", "locals", "globals"];

enum FixtureName {
    Literal(String),
    Computed,
}

impl<'t> Analysis<'t> {
    pub(super) fn fixture_facts(&self, root: Node<'t>) -> FixtureFacts {
        let mut facts = FixtureFacts {
            definitions: BTreeMap::new(),
            parametrized: Vec::new(),
            computed_names: false,
        };
        if self.is_conftest_or_test_module() {
            self.add_module_bindings(root, &mut facts);
        }
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            pending.extend(named_children(node));
            match node.kind() {
                "function_definition" => match self.fixture_name(node) {
                    Some(FixtureName::Literal(name)) => {
                        let value = self.fixture_value(node);
                        let definition = (node.start_byte(), value);
                        facts.definitions.entry(name).or_default().push(definition);
                    }
                    Some(FixtureName::Computed) => facts.computed_names = true,
                    None => {}
                },
                "call" if self.is_parametrize_call(node) => match self.parametrize_names(node) {
                    Some(names) => facts.parametrized.extend(names),
                    None => facts.computed_names = true,
                },
                "call" if self.is_undecorated_fixture_call(node) => facts.computed_names = true,
                _ => {}
            }
        }
        facts
    }

    fn add_module_bindings(&self, root: Node<'t>, facts: &mut FixtureFacts) {
        let fixture_functions = self.module_fixture_function_names(root);
        for (name, bindings) in self.module_bindings(root) {
            let fixture_count = fixture_functions
                .iter()
                .filter(|function| **function == name)
                .count();
            if bindings.len() > fixture_count {
                let pseudo = (usize::MAX, PythonFixtureValue::Other);
                facts
                    .definitions
                    .entry(name.to_string())
                    .or_default()
                    .push(pseudo);
            }
        }
        if has_a_star_import(root) || self.calls_a_namespace_function(root) {
            facts.computed_names = true;
        }
    }

    fn calls_a_namespace_function(&self, root: Node<'t>) -> bool {
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            if NESTED_SCOPES.contains(&node.kind()) {
                continue;
            }
            if self.is_namespace_reference(node) {
                return true;
            }
            pending.extend(named_children(node));
        }
        false
    }

    fn is_namespace_reference(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "identifier" => NAMESPACE_FUNCTIONS.contains(&text(node, self.source)),
            "attribute" => node
                .child_by_field_name("attribute")
                .is_some_and(|attribute| text(attribute, self.source) == "__dict__"),
            _ => false,
        }
    }

    fn module_fixture_function_names(&self, root: Node<'t>) -> Vec<&'t str> {
        named_children(root)
            .into_iter()
            .filter(|statement| statement.kind() == "decorated_definition")
            .filter_map(|statement| statement.child_by_field_name("definition"))
            .filter(|definition| self.fixture_name(*definition).is_some())
            .filter_map(|definition| definition.child_by_field_name("name"))
            .map(|name| text(name, self.source))
            .collect()
    }

    /// Gives the site class of a path that is temporary when one fixture parameter is a temporary path.
    /// The module must be a conftest.py or a test module, because a later plugin can override a plugin fixture.
    /// The parameter must have no default, and a module-level fixture of the same name must exist.
    pub(super) fn fixture_param_class(
        &self,
        expression: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<PythonSiteClass> {
        if !self.is_conftest_or_test_module() {
            return None;
        }
        let function = *chain.last()?;
        if function.kind != ScopeKind::Function || function.node.kind() != "function_definition" {
            return None;
        }
        self.fixture_name(function.node)?;
        let module = chain.first()?.node;
        let module_fixtures = self
            .module_fixture_names
            .get_or_init(|| self.scan_module_fixture_names(module));
        let function_name = text(function.node.child_by_field_name("name")?, self.source);
        self.requested_parameters(function.node)
            .into_iter()
            .filter(|parameter| module_fixtures.contains(*parameter))
            .find(|parameter| {
                self.with_temporary_parameter(function.node, parameter, || {
                    self.eval_path(expression, chain, 0) == PathEval::External
                })
            })
            .map(|parameter| PythonSiteClass::FixtureParam {
                function: function_name.to_string(),
                parameter: parameter.to_string(),
            })
    }

    /// Tells if pytest gives fixtures to the parameters of the function.
    /// That holds for a fixture and for a test function that pytest can collect.
    pub(super) fn requests_fixtures(&self, function: Node<'t>) -> bool {
        function.kind() == "function_definition"
            && (self.fixture_name(function).is_some() || self.is_collectable_test(function))
    }

    fn is_collectable_test(&self, function: Node<'t>) -> bool {
        let is_test_name = function
            .child_by_field_name("name")
            .is_some_and(|name| text(name, self.source).starts_with("test"));
        let owner = function
            .parent()
            .filter(|parent| parent.kind() == "decorated_definition")
            .unwrap_or(function)
            .parent()
            .and_then(|block| block.parent());
        let in_test_class = owner.is_some_and(|owner| {
            owner.kind() == "class_definition"
                && owner
                    .child_by_field_name("name")
                    .is_some_and(|name| text(name, self.source).starts_with("Test"))
        });
        let at_module_level = owner.is_none();
        is_test_name && self.is_test_module() && (at_module_level || in_test_class)
    }

    fn is_test_module(&self) -> bool {
        self.is_conftest_or_test_module() && self.file_name != "conftest.py"
    }

    fn is_conftest_or_test_module(&self) -> bool {
        let name = self.file_name.as_str();
        name == "conftest.py"
            || (name.starts_with("test_") && name.ends_with(".py"))
            || name.ends_with("_test.py")
    }

    fn fixture_name(&self, function: Node<'t>) -> Option<FixtureName> {
        let decorated = function
            .parent()
            .filter(|parent| parent.kind() == "decorated_definition")?;
        let decorator = named_children(decorated)
            .into_iter()
            .filter(|child| child.kind() == "decorator")
            .filter_map(|decorator| named_children(decorator).into_iter().next())
            .find(|expression| self.is_fixture_decorator(*expression))?;
        let default_name = || {
            let name = function.child_by_field_name("name")?;
            Some(FixtureName::Literal(text(name, self.source).to_string()))
        };
        if decorator.kind() != "call" {
            return default_name();
        }
        let args = Args::of(decorator, self.source);
        if args.opaque {
            return Some(FixtureName::Computed);
        }
        let Some(name) = args.get(usize::MAX, "name") else {
            return default_name();
        };
        let chain = [ScopeRef {
            node: root_of(function),
            kind: ScopeKind::Module,
        }];
        match self.const_string(name, &chain, 0) {
            Some(name) => Some(FixtureName::Literal(name)),
            None => Some(FixtureName::Computed),
        }
    }

    fn is_undecorated_fixture_call(&self, call: Node<'t>) -> bool {
        let is_decorator = call
            .parent()
            .is_some_and(|parent| parent.kind() == "decorator");
        !is_decorator && self.is_fixture_decorator(call)
    }

    fn is_fixture_decorator(&self, expression: Node<'t>) -> bool {
        let callee = match expression.kind() {
            "call" => expression.child_by_field_name("function"),
            _ => Some(expression),
        };
        callee
            .and_then(|callee| self.dotted_names(callee))
            .and_then(|names| names.last().cloned())
            .is_some_and(|last| FIXTURE_DECORATORS.contains(&last.as_str()))
    }

    fn is_allowed_method_call(&self, callee: Node<'t>) -> bool {
        let is_allowed_method = callee.kind() == "attribute"
            && callee
                .child_by_field_name("attribute")
                .is_some_and(|method| ALLOWED_METHODS.contains(&text(method, self.source)));
        is_allowed_method
            || self.dotted_names(callee).is_some_and(|names| {
                ALLOWED_DOTTED_FUNCTIONS
                    .iter()
                    .any(|expected| is_exactly(&names, expected))
            })
    }

    fn has_only_fixture_decorators(&self, function: Node<'t>) -> bool {
        function
            .parent()
            .filter(|parent| parent.kind() == "decorated_definition")
            .is_none_or(|decorated| {
                named_children(decorated)
                    .into_iter()
                    .filter(|child| child.kind() == "decorator")
                    .filter_map(|decorator| named_children(decorator).into_iter().next())
                    .all(|expression| self.is_fixture_decorator(expression))
            })
    }

    fn fixture_value(&self, function: Node<'t>) -> PythonFixtureValue {
        if !self.has_only_fixture_decorators(function)
            || calls_beyond_known_paths(function, self, &mut HashSet::new())
        {
            return PythonFixtureValue::Other;
        }
        let chain = scope_chain(function);
        let requested = self.requested_parameters(function);
        let values: Vec<PythonFixtureValue> = produced_values(function)
            .into_iter()
            .map(|value| match value {
                Some(value) => self.produced_value(value, &chain, &requested),
                None => PythonFixtureValue::Other,
            })
            .collect();
        match values.split_first() {
            Some((first, rest)) if rest.iter().all(|value| value == first) => first.clone(),
            _ => PythonFixtureValue::Other,
        }
    }

    fn produced_value(
        &self,
        value: Node<'t>,
        chain: &[ScopeRef<'t>],
        requested: &[&'t str],
    ) -> PythonFixtureValue {
        let value = unwrap_parentheses(value);
        if value.kind() == "identifier" {
            let name = text(value, self.source);
            let is_parameter = matches!(
                self.lookup(name, chain),
                Some((depth, [Binding::Param { .. }])) if depth + 1 == chain.len()
            );
            if is_parameter && !self.is_reassigned(name) {
                return match requested.contains(&name) {
                    true => PythonFixtureValue::Parameter(name.to_string()),
                    false => PythonFixtureValue::Other,
                };
            }
        }
        match self.eval_path(value, chain, 0) {
            PathEval::External => PythonFixtureValue::Temporary,
            _ => PythonFixtureValue::Other,
        }
    }

    fn is_link_call(&self, call: Node<'t>) -> bool {
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        let is_link_method = function.kind() == "attribute"
            && function
                .child_by_field_name("attribute")
                .is_some_and(|method| LINK_METHODS.contains(&text(method, self.source)));
        is_link_method
            || self.dotted_names(function).is_some_and(|names| {
                LINK_FUNCTIONS
                    .iter()
                    .any(|expected| is_exactly(&names, expected))
            })
    }

    fn with_temporary_parameter<R>(
        &self,
        function: Node<'t>,
        parameter: &str,
        evaluate: impl FnOnce() -> R,
    ) -> R {
        let previous = self
            .temporary_parameter
            .replace(Some((function.id(), parameter.to_string())));
        let result = evaluate();
        self.temporary_parameter.replace(previous);
        result
    }

    pub(super) fn is_temporary_parameter(&self, function: Node<'t>, parameter: &str) -> bool {
        self.temporary_parameter
            .borrow()
            .as_ref()
            .is_some_and(|(id, name)| *id == function.id() && name == parameter)
    }

    fn requested_parameters(&self, function: Node<'t>) -> Vec<&'t str> {
        let Some(parameters) = function.child_by_field_name("parameters") else {
            return Vec::new();
        };
        named_children(parameters)
            .into_iter()
            .filter_map(|parameter| match parameter.kind() {
                "identifier" => Some(parameter),
                "typed_parameter" => named_children(parameter)
                    .into_iter()
                    .find(|child| child.kind() == "identifier"),
                _ => None,
            })
            .map(|name| text(name, self.source))
            .collect()
    }

    fn scan_module_fixture_names(&self, root: Node<'t>) -> HashSet<String> {
        named_children(root)
            .into_iter()
            .filter(|statement| statement.kind() == "decorated_definition")
            .filter_map(|statement| statement.child_by_field_name("definition"))
            .filter_map(|definition| match self.fixture_name(definition) {
                Some(FixtureName::Literal(name)) => Some(name),
                _ => None,
            })
            .collect()
    }

    fn is_parametrize_call(&self, call: Node<'t>) -> bool {
        let Some(function) = call.child_by_field_name("function") else {
            return false;
        };
        match function.kind() {
            "attribute" => function
                .child_by_field_name("attribute")
                .is_some_and(|attribute| text(attribute, self.source) == "parametrize"),
            "identifier" => self.is_parametrize_alias(root_of(call), function),
            _ => false,
        }
    }

    fn is_parametrize_alias(&self, root: Node<'t>, callee: Node<'t>) -> bool {
        let module = ScopeRef {
            node: root,
            kind: ScopeKind::Module,
        };
        let is_parametrize = |names: Option<Vec<String>>| {
            names.is_some_and(|names| names.last().is_some_and(|last| last == "parametrize"))
        };
        let name = text(callee, self.source);
        self.scope_bindings(module, name)
            .iter()
            .any(|binding| match binding {
                Binding::Assign(value) => is_parametrize(self.dotted_names(*value)),
                Binding::Import { .. } => is_parametrize(self.dotted_names(callee)),
                _ => false,
            })
    }

    fn parametrize_names(&self, call: Node<'t>) -> Option<Vec<String>> {
        let args = Args::of(call, self.source);
        if args.opaque {
            return None;
        }
        let argnames = unwrap_parentheses(args.get(0, "argnames")?);
        let chain = [ScopeRef {
            node: root_of(call),
            kind: ScopeKind::Module,
        }];
        let strings = match argnames.kind() {
            "list" | "tuple" => named_children(argnames)
                .into_iter()
                .map(|name| self.const_string(name, &chain, 0))
                .collect::<Option<Vec<_>>>()?,
            _ => vec![self.const_string(argnames, &chain, 0)?],
        };
        Some(
            strings
                .iter()
                .flat_map(|names| names.split(','))
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
        )
    }
}

fn has_a_star_import(root: Node<'_>) -> bool {
    named_children(root)
        .into_iter()
        .filter(|statement| statement.kind() == "import_from_statement")
        .any(|statement| {
            named_children(statement)
                .into_iter()
                .any(|child| child.kind() == "wildcard_import")
        })
}

fn produced_values(function: Node<'_>) -> Vec<Option<Node<'_>>> {
    let mut values = Vec::new();
    let mut pending = function
        .child_by_field_name("body")
        .into_iter()
        .collect::<Vec<_>>();
    while let Some(node) = pending.pop() {
        match node.kind() {
            kind if NESTED_SCOPES.contains(&kind) => continue,
            "return_statement" => values.push(named_children(node).into_iter().next()),
            "yield" => {
                let is_delegation = node
                    .child(1)
                    .is_some_and(|keyword| keyword.kind() == "from");
                values.push(
                    named_children(node)
                        .into_iter()
                        .next()
                        .filter(|_| !is_delegation),
                );
                continue;
            }
            _ => {}
        }
        pending.extend(named_children(node));
    }
    if values.is_empty() {
        values.push(None);
    }
    values
}

fn calls_beyond_known_paths<'t>(
    function: Node<'t>,
    analysis: &Analysis<'t>,
    visited: &mut HashSet<usize>,
) -> bool {
    if !visited.insert(function.id()) {
        return false;
    }
    let mut pending: Vec<Node<'t>> = function.child_by_field_name("body").into_iter().collect();
    while let Some(node) = pending.pop() {
        if NESTED_SCOPES.contains(&node.kind()) {
            continue;
        }
        pending.extend(named_children(node));
        if node.kind() != "call" {
            continue;
        }
        if analysis.is_link_call(node) {
            return true;
        }
        let Some(callee) = node.child_by_field_name("function") else {
            return true;
        };
        if callee.kind() != "identifier" {
            match analysis.is_allowed_method_call(callee) {
                true => continue,
                false => return true,
            }
        }
        let name = text(callee, analysis.source);
        if KNOWN_PATH_FUNCTIONS.contains(&name) {
            continue;
        }
        match function_of_the_file(function, name, analysis.source) {
            Some(called) if calls_beyond_known_paths(called, analysis, visited) => return true,
            Some(_) => {}
            None => return true,
        }
    }
    false
}

fn function_of_the_file<'t>(caller: Node<'t>, name: &str, source: &str) -> Option<Node<'t>> {
    let mut scope = Some(caller);
    while let Some(current) = scope {
        let body = match current.kind() {
            "function_definition" => current.child_by_field_name("body"),
            "module" => Some(current),
            _ => None,
        };
        if let Some(found) = body.and_then(|body| defined_function(body, name, source)) {
            return Some(found);
        }
        scope = current.parent();
    }
    None
}

fn defined_function<'t>(body: Node<'t>, name: &str, source: &str) -> Option<Node<'t>> {
    named_children(body)
        .into_iter()
        .filter_map(|statement| match statement.kind() {
            "decorated_definition" => statement.child_by_field_name("definition"),
            _ => Some(statement),
        })
        .filter(|definition| definition.kind() == "function_definition")
        .find(|definition| {
            definition
                .child_by_field_name("name")
                .is_some_and(|found| text(found, source) == name)
        })
}

fn root_of(node: Node<'_>) -> Node<'_> {
    let mut current = node;
    while let Some(parent) = current.parent() {
        current = parent;
    }
    current
}

fn scope_chain(node: Node<'_>) -> Vec<ScopeRef<'_>> {
    let mut chain = Vec::new();
    let mut current = Some(node);
    while let Some(scope) = current {
        let kind = match scope.kind() {
            "module" => Some(ScopeKind::Module),
            "function_definition" | "lambda" => Some(ScopeKind::Function),
            "class_definition" => Some(ScopeKind::Class),
            _ if is_comprehension(scope) => Some(ScopeKind::Comprehension),
            _ => None,
        };
        if let Some(kind) = kind {
            chain.push(ScopeRef { node: scope, kind });
        }
        current = scope.parent();
    }
    chain.reverse();
    chain
}
