use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use tree_sitter::Node;

use super::derivation::Derivation;
use super::helpers::Frame;
use super::imports::compact;
use super::loops::ContainerUseIndex;
use super::objects::RecordUseIndex;
use super::paths::PathEval;
use super::syntax::{field_children, named_children, parameter_form, text, ParameterForm};
use super::PythonPathAnchor;

const BINDING_VISIT_BUDGET: usize = 100_000;

const LOOP_PASS_BUDGET: usize = 1_000;

const FILE_LOOP_PASS_BUDGET: usize = 5_000;

type NameKey<'t> = (usize, &'t str, usize);

/// Results of names keyed by scope, name and depth, for an evaluation outside helper frames.
/// A result is stored only when no cycle cut and no budget cut happened below it.
/// So a stored result equals the result of a new walk, and the walk stays linear in the bindings.
pub(super) struct NameMemo<'t, R> {
    results: RefCell<HashMap<NameKey<'t>, R>>,
}

impl<R> Default for NameMemo<'_, R> {
    fn default() -> Self {
        Self {
            results: RefCell::new(HashMap::new()),
        }
    }
}

const TABLE_MUTATORS: &[&str] = &[
    "append",
    "extend",
    "insert",
    "add",
    "update",
    "setdefault",
    "pop",
    "popitem",
    "remove",
    "discard",
    "clear",
    "appendleft",
    "extendleft",
];

const STATEMENT_CONTAINERS: &[&str] = &[
    "block",
    "if_statement",
    "elif_clause",
    "else_clause",
    "while_statement",
    "try_statement",
    "except_clause",
    "except_group_clause",
    "finally_clause",
    "match_statement",
    "case_clause",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScopeKind {
    Module,
    Function,
    Class,
    Comprehension,
}

#[derive(Clone, Copy)]
pub(super) struct ScopeRef<'t> {
    pub(super) node: Node<'t>,
    pub(super) kind: ScopeKind,
}

#[derive(Clone)]
pub(super) enum Binding<'t> {
    Assign(Node<'t>),
    Param { function: String },
    Default(Node<'t>),
    Import { module: String, from_import: bool },
    Loop(Node<'t>),
    OuterLoop(Node<'t>),
    With(Node<'t>),
    Unpack { value: Node<'t>, index: usize },
    Function(Node<'t>),
    Rebound,
    Other,
}

type ScopeIndex<'t> = HashMap<String, Vec<Binding<'t>>>;

pub(super) struct ImportedModule {
    pub(super) name: String,
    pub(super) from_import: bool,
}

impl ImportedModule {
    pub(super) fn anchor(self) -> PythonPathAnchor {
        if self.from_import {
            PythonPathAnchor::ImportedNameFile(self.name)
        } else {
            PythonPathAnchor::ModuleFile(self.name)
        }
    }
}

pub(super) struct Analysis<'t> {
    pub(super) source: &'t str,
    pub(super) file_name: String,
    pub(super) is_init: bool,
    aliases: HashMap<String, String>,
    reassigned: HashSet<String>,
    mutated: HashSet<String>,
    scopes: HashMap<usize, ScopeIndex<'t>>,
    names_in_evaluation: RefCell<HashSet<(usize, &'t str)>>,
    pub(super) loop_elements: RefCell<HashMap<(usize, String), Node<'t>>>,
    pub(super) temporary_parameter: RefCell<Option<(usize, String)>>,
    pub(super) frames: RefCell<Vec<Frame<'t>>>,
    pub(super) path_memo: NameMemo<'t, PathEval>,
    pub(super) derivation_memo: NameMemo<'t, Derivation>,
    pub(super) module_fixture_names: OnceCell<HashSet<String>>,
    temp_param_uses: RefCell<BTreeSet<String>>,
    cuts: Cell<usize>,
    binding_visits: Cell<usize>,
    loop_passes: Cell<usize>,
    loop_nest_passes: Cell<(usize, usize)>,
    pub(super) container_uses: ContainerUseIndex<'t>,
    pub(super) record_uses: RecordUseIndex<'t>,
}

const TYPING_FLAGS: &[&str] = &["typing.TYPE_CHECKING", "typing_extensions.TYPE_CHECKING"];

pub(super) fn ends_with(names: &[String], suffix: &[&str]) -> bool {
    names.len() >= suffix.len()
        && names[names.len() - suffix.len()..]
            .iter()
            .zip(suffix)
            .all(|(name, expected)| name == expected)
}

pub(super) fn is_exactly(names: &[String], expected: &[&str]) -> bool {
    names.len() == expected.len() && ends_with(names, expected)
}

impl<'t> Analysis<'t> {
    pub(super) fn build(root: Node<'t>, source: &'t str, file_name: &str) -> Self {
        let mut analysis = Analysis {
            source,
            file_name: file_name.to_string(),
            is_init: file_name == "__init__.py",
            aliases: HashMap::new(),
            reassigned: HashSet::new(),
            mutated: HashSet::new(),
            scopes: HashMap::new(),
            names_in_evaluation: RefCell::new(HashSet::new()),
            loop_elements: RefCell::new(HashMap::new()),
            temporary_parameter: RefCell::new(None),
            frames: RefCell::new(Vec::new()),
            path_memo: NameMemo::default(),
            derivation_memo: NameMemo::default(),
            module_fixture_names: OnceCell::new(),
            temp_param_uses: RefCell::new(BTreeSet::new()),
            cuts: Cell::new(0),
            binding_visits: Cell::new(0),
            loop_passes: Cell::new(0),
            loop_nest_passes: Cell::new((usize::MAX, 0)),
            container_uses: ContainerUseIndex::default(),
            record_uses: RecordUseIndex::default(),
        };
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            analysis.record_file_facts(node);
            if let Some(index) = analysis.index_scope(node) {
                analysis.scopes.insert(node.id(), index);
            }
            pending.extend(named_children(node));
        }
        analysis
    }

    pub(super) fn is_reassigned(&self, name: &str) -> bool {
        self.reassigned.contains(name)
    }

    pub(super) fn is_mutated(&self, name: &str) -> bool {
        self.mutated.contains(name)
    }

    /// Evaluates the bindings of a name once per evaluation path.
    /// A binding that reads the same name again gets `on_cycle`, the value that the depth limit gives.
    /// This stops the exponential walk of rebinding chains such as `url = url.copy_with()`.
    pub(super) fn evaluate_name<R>(
        &self,
        scope: ScopeRef<'t>,
        name: &'t str,
        on_cycle: R,
        evaluate: impl FnOnce() -> R,
    ) -> R {
        let key = (scope.node.id(), name);
        if !self.names_in_evaluation.borrow_mut().insert(key) {
            self.cuts.set(self.cuts.get() + 1);
            return on_cycle;
        }
        let result = evaluate();
        self.names_in_evaluation.borrow_mut().remove(&key);
        result
    }

    /// Gives the stored result of a name or evaluates it once.
    /// A helper frame, a loop pass and a temporary fixture parameter change the value of a name,
    /// so the memo is used only when none of them is active.
    pub(super) fn remembered<R: Clone>(
        &self,
        memo: &NameMemo<'t, R>,
        key: NameKey<'t>,
        evaluate: impl FnOnce() -> R,
    ) -> R {
        let is_context_free = self.is_context_free();
        if is_context_free {
            if let Some(result) = memo.results.borrow().get(&key) {
                return result.clone();
            }
        }
        let cuts = self.cuts.get();
        let result = evaluate();
        if is_context_free && self.cuts.get() == cuts {
            memo.results.borrow_mut().insert(key, result.clone());
        }
        result
    }

    fn is_context_free(&self) -> bool {
        self.frames.borrow().is_empty()
            && self.loop_elements.borrow().is_empty()
            && self.temporary_parameter.borrow().is_none()
    }

    /// Counts the visit of one binding and tells if the budget of the file allows it.
    /// An exhausted budget is a cut, so a result below it is not stored.
    pub(super) fn visit_binding(&self) -> bool {
        let visits = self.binding_visits.get() + 1;
        self.binding_visits.set(visits);
        if visits > BINDING_VISIT_BUDGET {
            self.cuts.set(self.cuts.get() + 1);
            return false;
        }
        true
    }

    /// Counts the passes of literal loops and tells if the budgets allow more.
    /// Nested loops multiply their passes, so each loop nest has a budget and the file has a cap.
    pub(super) fn take_loop_passes(&self, loop_node: Node<'t>, passes: usize) -> bool {
        let nest = outermost_loop(loop_node).id();
        let (current, used) = self.loop_nest_passes.get();
        let nest_total = passes + if current == nest { used } else { 0 };
        let file_total = self.loop_passes.get() + passes;
        if nest_total > LOOP_PASS_BUDGET || file_total > FILE_LOOP_PASS_BUDGET {
            return false;
        }
        self.loop_nest_passes.set((nest, nest_total));
        self.loop_passes.set(file_total);
        true
    }

    pub(super) fn lookup(
        &self,
        name: &str,
        chain: &[ScopeRef<'t>],
    ) -> Option<(usize, &[Binding<'t>])> {
        let innermost = chain.len().checked_sub(1)?;
        for depth in (0..chain.len()).rev() {
            let scope = chain[depth];
            if scope.kind == ScopeKind::Class && depth != innermost {
                continue;
            }
            let found = self
                .scopes
                .get(&scope.node.id())
                .and_then(|index| index.get(name));
            if let Some(bindings) = found {
                return Some((depth, bindings.as_slice()));
            }
        }
        None
    }

    pub(super) fn module_bindings(
        &self,
        module: Node<'t>,
    ) -> impl Iterator<Item = (&str, &[Binding<'t>])> {
        self.scopes
            .get(&module.id())
            .into_iter()
            .flat_map(|index| index.iter())
            .map(|(name, bindings)| (name.as_str(), bindings.as_slice()))
    }

    pub(super) fn record_temp_param_use(&self, name: &str) {
        self.temp_param_uses.borrow_mut().insert(name.to_string());
    }

    pub(super) fn temp_param_uses(&self) -> Vec<String> {
        self.temp_param_uses.borrow().iter().cloned().collect()
    }

    pub(super) fn scope_bindings(&self, scope: ScopeRef<'t>, name: &str) -> &[Binding<'t>] {
        self.scopes
            .get(&scope.node.id())
            .and_then(|index| index.get(name))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn imported_module(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<ImportedModule> {
        let mut attributes = Vec::new();
        let mut root = node;
        while root.kind() == "attribute" {
            attributes.push(text(root.child_by_field_name("attribute")?, self.source));
            root = root.child_by_field_name("object")?;
        }
        if root.kind() != "identifier" || self.is_reassigned(text(root, self.source)) {
            return None;
        }
        let (_, bindings) = self.lookup(text(root, self.source), chain)?;
        let Some(Binding::Import { module, .. }) = bindings.first() else {
            return None;
        };
        let same_module = bindings.iter().all(
            |binding| matches!(binding, Binding::Import { module: other, .. } if other == module),
        );
        let from_import = bindings.iter().any(|binding| {
            matches!(
                binding,
                Binding::Import {
                    from_import: true,
                    ..
                }
            )
        });
        same_module.then(|| ImportedModule {
            name: attributes
                .iter()
                .rev()
                .fold(module.clone(), |path, attribute| {
                    format!("{path}.{attribute}")
                }),
            from_import,
        })
    }

    pub(super) fn is_typing_flag(&self, condition: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        match condition.kind() {
            "identifier" if text(condition, self.source) == "TYPE_CHECKING" => {
                match self.lookup("TYPE_CHECKING", chain) {
                    None => true,
                    Some((_, bindings)) => bindings.iter().all(|binding| match binding {
                        Binding::Import { module, .. } => TYPING_FLAGS.contains(&module.as_str()),
                        Binding::Assign(value) => value.kind() == "false",
                        _ => false,
                    }),
                }
            }
            "attribute" => self
                .imported_module(condition, chain)
                .is_some_and(|module| TYPING_FLAGS.contains(&module.name.as_str())),
            _ => false,
        }
    }

    pub(super) fn dotted_names(&self, node: Node<'t>) -> Option<Vec<String>> {
        let mut names = Vec::new();
        let mut current = node;
        loop {
            match current.kind() {
                "identifier" => {
                    names.push(text(current, self.source).to_string());
                    break;
                }
                "attribute" => {
                    names.push(
                        text(current.child_by_field_name("attribute")?, self.source).to_string(),
                    );
                    current = current.child_by_field_name("object")?;
                }
                _ => return None,
            }
        }
        names.reverse();
        if let Some(origin) = self.aliases.get(&names[0]) {
            let mut expanded: Vec<String> = origin.split('.').map(str::to_string).collect();
            expanded.extend(names.drain(1..));
            names = expanded;
        }
        Some(names)
    }

    fn record_file_facts(&mut self, node: Node<'t>) {
        match node.kind() {
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                self.record_aliases(node)
            }
            "global_statement" | "nonlocal_statement" => {
                for name in named_children(node) {
                    self.reassigned.insert(text(name, self.source).to_string());
                }
            }
            "assignment" | "augmented_assignment" => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.record_mutation_target(left, node.kind() == "augmented_assignment");
                }
            }
            "delete_statement" => {
                for target in named_children(node) {
                    self.record_mutation_target(target, false);
                }
            }
            "call" => self.record_mutating_call(node),
            _ => {}
        }
    }

    fn record_mutation_target(&mut self, target: Node<'t>, include_plain_name: bool) {
        match target.kind() {
            "subscript" => {
                if let Some(value) = target.child_by_field_name("value") {
                    if value.kind() == "identifier" {
                        self.mutated.insert(text(value, self.source).to_string());
                    }
                }
            }
            "identifier" if include_plain_name => {
                self.mutated.insert(text(target, self.source).to_string());
            }
            "expression_list" | "pattern_list" | "tuple_pattern" => {
                for item in named_children(target) {
                    self.record_mutation_target(item, include_plain_name);
                }
            }
            _ => {}
        }
    }

    fn record_mutating_call(&mut self, call: Node<'t>) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        if function.kind() != "attribute" {
            return;
        }
        let (Some(object), Some(attribute)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return;
        };
        if object.kind() == "identifier" && TABLE_MUTATORS.contains(&text(attribute, self.source)) {
            self.mutated.insert(text(object, self.source).to_string());
        }
    }

    fn record_aliases(&mut self, statement: Node<'t>) {
        let source = self.source;
        let names = field_children(statement, "name");
        if statement.kind() == "import_statement" {
            for name in names {
                match name.kind() {
                    "dotted_name" => {
                        let full = text(name, source).replace(' ', "");
                        let first = full.split('.').next().unwrap_or("").to_string();
                        self.aliases.insert(first.clone(), first);
                    }
                    "aliased_import" => {
                        if let (Some(module), Some(alias)) = (
                            name.child_by_field_name("name"),
                            name.child_by_field_name("alias"),
                        ) {
                            self.aliases.insert(
                                text(alias, source).to_string(),
                                text(module, source).replace(' ', ""),
                            );
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        let Some(module) = statement.child_by_field_name("module_name") else {
            return;
        };
        let module_name = if statement.kind() == "future_import_statement" {
            "__future__".to_string()
        } else if module.kind() == "dotted_name" {
            text(module, source).replace(' ', "")
        } else {
            return;
        };
        for name in names {
            let (imported, local) = match name.kind() {
                "dotted_name" => (text(name, source), text(name, source)),
                "aliased_import" => match (
                    name.child_by_field_name("name"),
                    name.child_by_field_name("alias"),
                ) {
                    (Some(imported), Some(alias)) => (text(imported, source), text(alias, source)),
                    _ => continue,
                },
                _ => continue,
            };
            self.aliases
                .insert(local.to_string(), format!("{module_name}.{imported}"));
        }
    }

    fn index_scope(&self, node: Node<'t>) -> Option<ScopeIndex<'t>> {
        let mut index = ScopeIndex::new();
        match node.kind() {
            "module" => {
                self.collect_statements(node, &mut index);
                self.collect_inline_bindings(node, &mut index);
            }
            "function_definition" => {
                let function = node
                    .child_by_field_name("name")
                    .map(|name| text(name, self.source))
                    .unwrap_or("<function>");
                if let Some(parameters) = node.child_by_field_name("parameters") {
                    self.collect_parameters(parameters, function, &mut index);
                }
                if let Some(body) = node.child_by_field_name("body") {
                    self.collect_statements(body, &mut index);
                    self.collect_inline_bindings(body, &mut index);
                }
            }
            "lambda" => {
                if let Some(parameters) = node.child_by_field_name("parameters") {
                    self.collect_parameters(parameters, "<lambda>", &mut index);
                }
            }
            "class_definition" => {
                if let Some(body) = node.child_by_field_name("body") {
                    self.collect_statements(body, &mut index);
                    self.collect_inline_bindings(body, &mut index);
                }
            }
            "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression" => {
                let clauses = named_children(node)
                    .into_iter()
                    .filter(|clause| clause.kind() == "for_in_clause");
                for (position, clause) in clauses.enumerate() {
                    let outer = position == 0;
                    self.bind_loop(clause, outer, &mut index);
                }
            }
            _ => return None,
        }
        Some(index)
    }

    fn collect_parameters(&self, parameters: Node<'t>, function: &str, index: &mut ScopeIndex<'t>) {
        for form in named_children(parameters)
            .into_iter()
            .filter_map(parameter_form)
        {
            let (name, default) = match form {
                ParameterForm::Plain(name)
                | ParameterForm::Splat(name)
                | ParameterForm::KeywordSplat(name) => (name, None),
                ParameterForm::Default { name, value } => (name, Some(value)),
                ParameterForm::Separator => continue,
            };
            let binding = match self.collected_default(parameters, default) {
                Some(default) => Binding::Default(default),
                None => Binding::Param {
                    function: function.to_string(),
                },
            };
            self.bind(index, name, binding);
        }
    }

    fn collected_default(
        &self,
        parameters: Node<'t>,
        default: Option<Node<'t>>,
    ) -> Option<Node<'t>> {
        let function = parameters.parent()?;
        default.filter(|_| self.requests_fixtures(function))
    }

    fn collect_statements(&self, container: Node<'t>, index: &mut ScopeIndex<'t>) {
        for statement in named_children(container) {
            match statement.kind() {
                "expression_statement" => {
                    for expression in named_children(statement) {
                        self.bind_expression(expression, index);
                    }
                }
                "function_definition" => match statement.child_by_field_name("name") {
                    Some(name) => self.bind(index, name, Binding::Function(statement)),
                    None => self.bind_definition(statement, index),
                },
                "class_definition" => self.bind_definition(statement, index),
                "decorated_definition" => {
                    if let Some(definition) = statement.child_by_field_name("definition") {
                        self.bind_definition(definition, index);
                    }
                }
                "import_statement" | "import_from_statement" | "future_import_statement" => {
                    self.bind_imports(statement, index)
                }
                "for_statement" => {
                    self.bind_loop(statement, false, index);
                    self.collect_statements(statement, index);
                }
                "with_statement" => {
                    self.bind_with(statement, index);
                    self.collect_statements(statement, index);
                }
                "delete_statement" => {
                    for target in named_children(statement) {
                        self.bind_other_targets(target, index);
                    }
                }
                kind if STATEMENT_CONTAINERS.contains(&kind) => {
                    if kind == "except_clause" || kind == "except_group_clause" {
                        self.bind_except_alias(statement, index);
                    }
                    self.collect_statements(statement, index)
                }
                _ => {}
            }
        }
    }

    fn collect_inline_bindings(&self, container: Node<'t>, index: &mut ScopeIndex<'t>) {
        let mut pending = vec![container];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "named_expression" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        self.bind(index, name, Binding::Rebound);
                    }
                }
                "case_pattern" => {
                    for identifier in capture_identifiers(node) {
                        self.bind(index, identifier, Binding::Other);
                    }
                    continue;
                }
                "lambda" => {
                    pending.extend(node.child_by_field_name("parameters"));
                    continue;
                }
                "function_definition" | "class_definition" => {
                    let body = node.child_by_field_name("body");
                    pending.extend(
                        named_children(node)
                            .into_iter()
                            .filter(|child| Some(*child) != body),
                    );
                    continue;
                }
                _ => {}
            }
            pending.extend(named_children(node));
        }
    }

    fn bind(&self, index: &mut ScopeIndex<'t>, name: Node<'t>, binding: Binding<'t>) {
        index
            .entry(text(name, self.source).to_string())
            .or_default()
            .push(binding);
    }

    fn bind_definition(&self, definition: Node<'t>, index: &mut ScopeIndex<'t>) {
        if let Some(name) = definition.child_by_field_name("name") {
            self.bind(index, name, Binding::Other);
        }
    }

    fn bind_imports(&self, statement: Node<'t>, index: &mut ScopeIndex<'t>) {
        let from_module = match statement.kind() {
            "import_statement" => None,
            "future_import_statement" => Some("__future__".to_string()),
            _ => match statement.child_by_field_name("module_name") {
                Some(module) => Some(compact(text(module, self.source))),
                None => return,
            },
        };
        for name in field_children(statement, "name") {
            let imported =
                |node: Option<Node<'t>>| node.map(|node| compact(text(node, self.source)));
            let (bound, module) = match (name.kind(), &from_module) {
                ("aliased_import", None) => (
                    name.child_by_field_name("alias"),
                    imported(name.child_by_field_name("name")),
                ),
                ("aliased_import", Some(from)) => (
                    name.child_by_field_name("alias"),
                    imported(name.child_by_field_name("name"))
                        .map(|module| join_module(from, &module)),
                ),
                ("dotted_name", None) => {
                    let first = named_children(name).into_iter().next();
                    (
                        first,
                        first.map(|first| text(first, self.source).to_string()),
                    )
                }
                ("dotted_name", Some(from)) => (
                    Some(name),
                    imported(Some(name)).map(|module| join_module(from, &module)),
                ),
                _ => continue,
            };
            if let (Some(bound), Some(module)) = (bound, module) {
                let from_import = from_module.is_some();
                self.bind(
                    index,
                    bound,
                    Binding::Import {
                        module,
                        from_import,
                    },
                );
            }
        }
    }

    fn bind_expression(&self, expression: Node<'t>, index: &mut ScopeIndex<'t>) {
        match expression.kind() {
            "assignment" => {
                let (Some(left), right) = (
                    expression.child_by_field_name("left"),
                    expression.child_by_field_name("right"),
                ) else {
                    return;
                };
                let mut value = right;
                while let Some(inner) = value.filter(|node| node.kind() == "assignment") {
                    self.bind_expression(inner, index);
                    value = inner.child_by_field_name("right");
                }
                if left.kind() == "identifier" {
                    let binding = value.map_or(Binding::Other, Binding::Assign);
                    self.bind(index, left, binding);
                } else if let (Some(value), Some(names)) = (value, plain_names(left)) {
                    for (position, name) in names.into_iter().enumerate() {
                        let binding = Binding::Unpack {
                            value,
                            index: position,
                        };
                        self.bind(index, name, binding);
                    }
                } else {
                    self.bind_rebound_targets(left, index);
                }
            }
            "augmented_assignment" => {
                if let Some(left) = expression.child_by_field_name("left") {
                    self.bind_rebound_targets(left, index);
                }
            }
            "named_expression" => {
                if let Some(name) = expression.child_by_field_name("name") {
                    self.bind(index, name, Binding::Rebound);
                }
            }
            _ => {}
        }
    }

    fn bind_rebound_targets(&self, target: Node<'t>, index: &mut ScopeIndex<'t>) {
        for identifier in pattern_identifiers(target) {
            self.bind(index, identifier, Binding::Rebound);
        }
    }

    fn bind_other_targets(&self, target: Node<'t>, index: &mut ScopeIndex<'t>) {
        for identifier in pattern_identifiers(target) {
            self.bind(index, identifier, Binding::Other);
        }
    }

    fn bind_loop(&self, loop_node: Node<'t>, outer: bool, index: &mut ScopeIndex<'t>) {
        let (Some(left), Some(right)) = (
            loop_node.child_by_field_name("left"),
            loop_node.child_by_field_name("right"),
        ) else {
            return;
        };
        for identifier in pattern_identifiers(left) {
            let binding = if outer {
                Binding::OuterLoop(right)
            } else {
                Binding::Loop(right)
            };
            self.bind(index, identifier, binding);
        }
    }

    fn bind_with(&self, statement: Node<'t>, index: &mut ScopeIndex<'t>) {
        for clause in named_children(statement) {
            if clause.kind() != "with_clause" {
                continue;
            }
            for item in named_children(clause) {
                let Some(value) = item.child_by_field_name("value") else {
                    continue;
                };
                if value.kind() != "as_pattern" {
                    continue;
                }
                let (Some(context), Some(alias)) = (
                    named_children(value).into_iter().next(),
                    value.child_by_field_name("alias"),
                ) else {
                    continue;
                };
                let identifiers = pattern_identifiers(alias);
                let is_plain_name = identifiers.len() == 1
                    && named_children(alias)
                        .first()
                        .is_some_and(|target| target.kind() == "identifier");
                for identifier in identifiers {
                    let binding = if is_plain_name {
                        Binding::With(context)
                    } else {
                        Binding::Other
                    };
                    self.bind(index, identifier, binding);
                }
            }
        }
    }

    fn bind_except_alias(&self, clause: Node<'t>, index: &mut ScopeIndex<'t>) {
        for child in named_children(clause) {
            if child.kind() == "as_pattern" {
                if let Some(alias) = child.child_by_field_name("alias") {
                    self.bind_other_targets(alias, index);
                }
            }
        }
    }
}

fn join_module(from: &str, imported: &str) -> String {
    if from.ends_with('.') {
        format!("{from}{imported}")
    } else {
        format!("{from}.{imported}")
    }
}

fn capture_identifiers(pattern: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut pending = vec![pattern];
    while let Some(node) = pending.pop() {
        let children = named_children(node);
        match node.kind() {
            "dotted_name" => {
                if let [name] = children.as_slice() {
                    found.push(*name);
                }
            }
            "splat_pattern" => {
                found.extend(
                    children
                        .into_iter()
                        .filter(|child| child.kind() == "identifier"),
                );
            }
            "as_pattern" => {
                for child in children {
                    if child.kind() == "identifier" {
                        found.push(child);
                    } else {
                        pending.push(child);
                    }
                }
            }
            "keyword_pattern" => {
                pending.extend(
                    children
                        .into_iter()
                        .filter(|child| child.kind() != "identifier"),
                );
            }
            "class_pattern" => pending.extend(children.into_iter().skip(1)),
            _ => pending.extend(children),
        }
    }
    found
}

fn plain_names(target: Node<'_>) -> Option<Vec<Node<'_>>> {
    let target = match target.kind() {
        "pattern_list" | "tuple_pattern" | "list_pattern" => target,
        _ => return None,
    };
    let names = named_children(target);
    names
        .iter()
        .all(|name| name.kind() == "identifier")
        .then_some(names)
}

fn pattern_identifiers(target: Node<'_>) -> Vec<Node<'_>> {
    match target.kind() {
        "identifier" => vec![target],
        "as_pattern_target"
        | "pattern_list"
        | "tuple_pattern"
        | "list_pattern"
        | "list_splat_pattern"
        | "parenthesized_expression"
        | "expression_list" => named_children(target)
            .into_iter()
            .flat_map(pattern_identifiers)
            .collect(),
        _ => Vec::new(),
    }
}

const LOOP_KINDS: &[&str] = &[
    "for_statement",
    "list_comprehension",
    "set_comprehension",
    "dictionary_comprehension",
    "generator_expression",
];

fn outermost_loop(node: Node<'_>) -> Node<'_> {
    let mut outermost = node;
    let mut current = node.parent();
    while let Some(parent) = current {
        if LOOP_KINDS.contains(&parent.kind()) {
            outermost = parent;
        }
        current = parent.parent();
    }
    outermost
}
