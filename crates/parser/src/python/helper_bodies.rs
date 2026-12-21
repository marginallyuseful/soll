use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::syntax::{field_children, named_children, text};
use super::PythonTestLiteral;

const TEST_CLASS_PREFIX: &str = "Test";
const HOOK_PREFIX: &str = "pytest_";
const MODULE_GETATTR: &str = "__getattr__";
const DYNAMIC_ACCESS_NAMES: [&str; 16] = [
    "globals",
    "vars",
    "locals",
    "exec",
    "eval",
    "getattr",
    "modules",
    "import_module",
    "__import__",
    "getmodule",
    "f_globals",
    "f_locals",
    "f_back",
    "_getframe",
    "currentframe",
    "stack",
];
const INIT_SUBCLASS: &str = "__init_subclass__";
const METACLASS_KEYWORD: &str = "metaclass";
const EXEMPT_BASES: [&str; 2] = ["unittest.TestCase", "object"];
const PYTEST_MARK_PREFIX: &str = "pytest.mark.";
const PYTEST_FIXTURE: &str = "pytest.fixture";
const PATCH_ROOTS: [&str; 2] = ["unittest.mock.patch", "mock.patch"];
const PATCH_VARIANTS: [&str; 3] = ["", ".object", ".dict"];

#[derive(Default)]
pub(super) struct TestTimeBodies {
    pub tests: Vec<PythonTestLiteral>,
    pub helpers: Vec<PythonTestLiteral>,
}

/// Returns the bodies of the test functions and helpers that no import-time code reaches, so they run after collection.
/// A reference is any identifier with the name of the body owner. A decorator outside the allow-list references its owner too.
/// Dynamic access, frame access and an import of the file itself reach every body. A class with a metaclass, an `__init_subclass__` or a foreign base reaches its bodies.
/// A file with a syntax error or without a test function has no test-time body.
pub(super) fn test_time_bodies(
    root: Node<'_>,
    source: &str,
    file_stem: &str,
    test_bodies: Vec<PythonTestLiteral>,
) -> TestTimeBodies {
    if root.has_error() || test_bodies.is_empty() {
        return TestTimeBodies::default();
    }
    let mut collector = Collector {
        source,
        file_stem,
        imports: import_origins(root, source),
        class_headers: class_headers(root, source),
        test_body_spans: test_bodies
            .iter()
            .map(|body| (body.start, body.end))
            .collect(),
        units: Vec::new(),
        import_time: References::default(),
    };
    collector.walk(root);
    collector.bodies_that_import_time_code_cannot_reach(test_bodies)
}

#[derive(Default)]
struct References {
    names: HashSet<String>,
    reaches_every_unit: bool,
}

impl References {
    fn add(&mut self, name: &str) {
        if DYNAMIC_ACCESS_NAMES.contains(&name) {
            self.reaches_every_unit = true;
        }
        self.names.insert(name.to_string());
    }
}

#[derive(PartialEq)]
enum UnitKind {
    Test,
    Helper,
    Class,
}

struct Unit {
    name: String,
    kind: UnitKind,
    bodies: Vec<PythonTestLiteral>,
    references: References,
    member_names: HashSet<String>,
    class_body_names: HashSet<String>,
}

impl Unit {
    fn new(name: &str, kind: UnitKind) -> Self {
        Self {
            name: name.to_string(),
            kind,
            bodies: Vec::new(),
            references: References::default(),
            member_names: HashSet::new(),
            class_body_names: HashSet::new(),
        }
    }

    fn runs_a_member_in_its_class_body(&self) -> bool {
        !self.class_body_names.is_disjoint(&self.member_names)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    ImportTime,
    TestClassBody,
    ClassBody(usize),
    Unit(usize),
}

struct ClassHeader {
    hazard: bool,
    bases: Vec<Option<String>>,
}

struct Collector<'s> {
    source: &'s str,
    file_stem: &'s str,
    imports: HashMap<String, Vec<String>>,
    class_headers: HashMap<String, Vec<ClassHeader>>,
    test_body_spans: HashSet<(u32, u32)>,
    units: Vec<Unit>,
    import_time: References,
}

type Pending<'t> = Vec<(Node<'t>, Place)>;

impl Collector<'_> {
    fn walk(&mut self, root: Node<'_>) {
        let mut pending: Pending<'_> = vec![(root, Place::ImportTime)];
        while let Some((node, place)) = pending.pop() {
            match node.kind() {
                "identifier" => self.reference(text(node, self.source), place),
                "function_definition" => self.function(node, place, &mut pending),
                "class_definition" => self.class(node, place, &mut pending),
                "import_statement" | "import_from_statement" => {
                    if imports_module_named(node, self.file_stem, self.source) {
                        self.reach_every_unit(place);
                    }
                    push_children(node, place, &mut pending);
                }
                "decorated_definition" => {
                    self.reference_decorated_class(node, place);
                    self.reference_definition_that_a_decorator_can_call(node, place);
                    push_children(node, place, &mut pending);
                }
                _ => push_children(node, place, &mut pending),
            }
        }
    }

    fn reference(&mut self, name: &str, place: Place) {
        match place {
            Place::Unit(unit) => self.units[unit].references.add(name),
            Place::ClassBody(class) => {
                self.units[class].class_body_names.insert(name.to_string());
                self.import_time.add(name);
            }
            Place::ImportTime | Place::TestClassBody => self.import_time.add(name),
        }
    }

    fn reach_every_unit(&mut self, place: Place) {
        match place {
            Place::Unit(unit) => self.units[unit].references.reaches_every_unit = true,
            Place::ImportTime | Place::TestClassBody | Place::ClassBody(_) => {
                self.import_time.reaches_every_unit = true;
            }
        }
    }

    fn reference_decorated_class(&mut self, decorated: Node<'_>, place: Place) {
        let Some(class) = decorated
            .child_by_field_name("definition")
            .filter(|definition| definition.kind() == "class_definition")
        else {
            return;
        };
        if let Some(name) = class.child_by_field_name("name") {
            self.reference(text(name, self.source), place);
        }
        if let Place::ClassBody(outer) = place {
            let outer_name = self.units[outer].name.clone();
            self.import_time.add(&outer_name);
        }
    }

    fn reference_definition_that_a_decorator_can_call(
        &mut self,
        decorated: Node<'_>,
        place: Place,
    ) {
        let Some(definition) = decorated.child_by_field_name("definition") else {
            return;
        };
        let has_unknown_decorator = named_children(decorated)
            .into_iter()
            .filter(|child| child.kind() == "decorator")
            .any(|decorator| !self.is_allow_listed(decorator));
        if has_unknown_decorator {
            for name in names_defined_within(definition, self.source) {
                self.reference(name, place);
            }
        }
    }

    fn is_allow_listed(&self, decorator: Node<'_>) -> bool {
        let Some(name) =
            decorator_callee(decorator).and_then(|callee| dotted_name(callee, self.source))
        else {
            return false;
        };
        let (head, rest) = match name.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (name.as_str(), None),
        };
        self.imports.get(head).is_some_and(|origins| {
            origins.iter().all(|origin| match rest {
                Some(rest) => is_allow_listed_name(&format!("{origin}.{rest}")),
                None => is_allow_listed_name(origin),
            })
        })
    }

    fn function<'t>(&mut self, function: Node<'t>, place: Place, pending: &mut Pending<'t>) {
        let name = function
            .child_by_field_name("name")
            .map_or("", |name| text(name, self.source));
        let body = function.child_by_field_name("body");
        let body_place = match body {
            Some(body) => self.body_place(name, body, place),
            None => Place::ImportTime,
        };
        if let Place::ClassBody(class) = place {
            self.units[class].member_names.insert(name.to_string());
        }
        if name == MODULE_GETATTR && place == Place::ImportTime {
            self.import_time.reaches_every_unit = true;
        }
        let name_node = function.child_by_field_name("name");
        for child in named_children(function)
            .into_iter()
            .filter(|child| Some(*child) != name_node)
        {
            if Some(child) == body {
                pending.push((child, body_place));
            } else if child.kind() == "parameters" {
                pending.extend(parameter_parts(child).into_iter().map(|part| (part, place)));
            } else {
                pending.push((child, place));
            }
        }
    }

    fn body_place(&mut self, name: &str, body: Node<'_>, place: Place) -> Place {
        let literal = PythonTestLiteral {
            value: name.to_string(),
            start: body.start_byte() as u32,
            end: body.end_byte() as u32,
        };
        match place {
            Place::Unit(_) => place,
            Place::ClassBody(class) => {
                self.units[class].bodies.push(literal);
                Place::Unit(class)
            }
            Place::ImportTime | Place::TestClassBody => {
                if self.test_body_spans.contains(&(literal.start, literal.end)) {
                    self.add_unit(name, UnitKind::Test, literal)
                } else if place == Place::ImportTime && !name.starts_with(HOOK_PREFIX) {
                    self.add_unit(name, UnitKind::Helper, literal)
                } else {
                    Place::ImportTime
                }
            }
        }
    }

    fn add_unit(&mut self, name: &str, kind: UnitKind, body: PythonTestLiteral) -> Place {
        let mut unit = Unit::new(name, kind);
        unit.bodies.push(body);
        self.units.push(unit);
        Place::Unit(self.units.len() - 1)
    }

    fn class<'t>(&mut self, class: Node<'t>, place: Place, pending: &mut Pending<'t>) {
        let name_node = class.child_by_field_name("name");
        let name = name_node.map_or("", |name| text(name, self.source));
        let body = class.child_by_field_name("body");
        if self.class_runs_import_time_code(name) {
            for defined in names_defined_within(class, self.source) {
                self.reference(defined, place);
            }
        }
        let body_place = match place {
            Place::ImportTime if name.starts_with(TEST_CLASS_PREFIX) => Place::TestClassBody,
            Place::ImportTime => {
                self.units.push(Unit::new(name, UnitKind::Class));
                Place::ClassBody(self.units.len() - 1)
            }
            Place::ClassBody(outer) => {
                self.units[outer].member_names.insert(name.to_string());
                place
            }
            other => other,
        };
        for child in named_children(class) {
            if Some(child) == body {
                pending.push((child, body_place));
            } else if Some(child) != name_node {
                pending.push((child, place));
            }
        }
    }

    fn class_runs_import_time_code(&self, name: &str) -> bool {
        let mut visited = HashSet::new();
        let mut pending = vec![name.to_string()];
        while let Some(current) = pending.pop() {
            if !visited.insert(current.clone()) {
                continue;
            }
            let headers = self
                .class_headers
                .get(&current)
                .map_or(&[][..], Vec::as_slice);
            for header in headers {
                if header.hazard {
                    return true;
                }
                for base in &header.bases {
                    match base {
                        None => return true,
                        Some(base) if self.class_headers.contains_key(base) => {
                            pending.push(base.clone());
                        }
                        Some(base) if self.is_exempt_base(base) => {}
                        Some(_) => return true,
                    }
                }
            }
        }
        false
    }

    fn is_exempt_base(&self, name: &str) -> bool {
        let (head, rest) = match name.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (name, None),
        };
        match self.imports.get(head) {
            Some(origins) => origins.iter().all(|origin| match rest {
                Some(rest) => EXEMPT_BASES.contains(&format!("{origin}.{rest}").as_str()),
                None => EXEMPT_BASES.contains(&origin.as_str()),
            }),
            None => EXEMPT_BASES.contains(&name),
        }
    }

    fn bodies_that_import_time_code_cannot_reach(
        self,
        test_bodies: Vec<PythonTestLiteral>,
    ) -> TestTimeBodies {
        let Some(reached) = self.units_that_import_time_code_reaches() else {
            return TestTimeBodies::default();
        };
        let reached_test_spans: HashSet<(u32, u32)> = self
            .units
            .iter()
            .zip(&reached)
            .filter(|(unit, reached)| unit.kind == UnitKind::Test && **reached)
            .flat_map(|(unit, _)| unit.bodies.iter().map(|body| (body.start, body.end)))
            .collect();
        let tests = test_bodies
            .into_iter()
            .filter(|body| !reached_test_spans.contains(&(body.start, body.end)))
            .collect();
        let helpers = self
            .units
            .iter()
            .zip(reached)
            .filter(|(unit, reached)| unit.kind != UnitKind::Test && !reached)
            .flat_map(|(unit, _)| unit.bodies.iter().cloned())
            .collect();
        TestTimeBodies { tests, helpers }
    }

    fn units_that_import_time_code_reaches(&self) -> Option<Vec<bool>> {
        let mut reached = vec![false; self.units.len()];
        let mut every_unit = self.import_time.reaches_every_unit;
        let mut pending: Vec<&str> = self.import_time.names.iter().map(String::as_str).collect();
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            by_name.entry(unit.name.as_str()).or_default().push(index);
            if unit.runs_a_member_in_its_class_body() {
                reached[index] = true;
                every_unit |= unit.references.reaches_every_unit;
                pending.extend(unit.references.names.iter().map(String::as_str));
            }
        }
        while let Some(name) = pending.pop() {
            for &index in by_name.get(name).map(Vec::as_slice).unwrap_or(&[]) {
                if !reached[index] {
                    reached[index] = true;
                    let unit = &self.units[index];
                    every_unit |= unit.references.reaches_every_unit;
                    pending.extend(unit.references.names.iter().map(String::as_str));
                }
            }
        }
        (!every_unit).then_some(reached)
    }
}

fn class_headers(root: Node<'_>, source: &str) -> HashMap<String, Vec<ClassHeader>> {
    let mut headers: HashMap<String, Vec<ClassHeader>> = HashMap::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let name = node
            .child_by_field_name("name")
            .filter(|_| node.kind() == "class_definition");
        if let Some(name) = name {
            headers
                .entry(text(name, source).to_string())
                .or_default()
                .push(class_header(node, source));
        }
        pending.extend(named_children(node));
    }
    headers
}

fn class_header(class: Node<'_>, source: &str) -> ClassHeader {
    let mut hazard = class
        .child_by_field_name("body")
        .is_some_and(|body| mentions_identifier(body, INIT_SUBCLASS, source));
    let mut bases = Vec::new();
    let arguments = class
        .child_by_field_name("superclasses")
        .map(named_children)
        .unwrap_or_default();
    for argument in arguments {
        if argument.kind() == "keyword_argument" {
            hazard |= argument
                .child_by_field_name("name")
                .is_some_and(|name| text(name, source) == METACLASS_KEYWORD);
        } else {
            bases.push(dotted_name(argument, source));
        }
    }
    ClassHeader { hazard, bases }
}

fn mentions_identifier(node: Node<'_>, name: &str, source: &str) -> bool {
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        if current.kind() == "identifier" && text(current, source) == name {
            return true;
        }
        pending.extend(named_children(current));
    }
    false
}

fn imports_module_named(statement: Node<'_>, stem: &str, source: &str) -> bool {
    let module = statement
        .child_by_field_name("module_name")
        .map(|module| text(module, source));
    let imported = field_children(statement, "name")
        .into_iter()
        .filter_map(|imported| match imported.kind() {
            "aliased_import" => imported.child_by_field_name("name"),
            _ => Some(imported),
        })
        .map(|path| text(path, source));
    module
        .into_iter()
        .chain(imported)
        .any(|path| path.rsplit('.').next() == Some(stem))
}

fn is_allow_listed_name(name: &str) -> bool {
    name.starts_with(PYTEST_MARK_PREFIX)
        || name == PYTEST_FIXTURE
        || PATCH_ROOTS.iter().any(|root| {
            PATCH_VARIANTS
                .iter()
                .any(|variant| name.strip_prefix(*root) == Some(*variant))
        })
}

fn decorator_callee(decorator: Node<'_>) -> Option<Node<'_>> {
    let expression = named_children(decorator).into_iter().next()?;
    if expression.kind() == "call" {
        expression.child_by_field_name("function")
    } else {
        Some(expression)
    }
}

fn dotted_name(node: Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "identifier" => Some(text(node, source).to_string()),
        "attribute" => {
            let object = dotted_name(node.child_by_field_name("object")?, source)?;
            let attribute = text(node.child_by_field_name("attribute")?, source);
            Some(format!("{object}.{attribute}"))
        }
        _ => None,
    }
}

fn names_defined_within<'s>(node: Node<'_>, source: &'s str) -> Vec<&'s str> {
    let mut names = Vec::new();
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        if matches!(current.kind(), "function_definition" | "class_definition") {
            names.extend(
                current
                    .child_by_field_name("name")
                    .map(|name| text(name, source)),
            );
        }
        pending.extend(named_children(current));
    }
    names
}

fn import_origins(root: Node<'_>, source: &str) -> HashMap<String, Vec<String>> {
    let mut origins: HashMap<String, Vec<String>> = HashMap::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "import_statement" | "import_from_statement" => {
                let module = node
                    .child_by_field_name("module_name")
                    .map(|module| text(module, source));
                for imported in field_children(node, "name") {
                    if let Some((local, origin)) = import_origin(imported, module, source) {
                        origins.entry(local).or_default().push(origin);
                    }
                }
            }
            _ => pending.extend(named_children(node)),
        }
    }
    origins
}

fn import_origin(
    imported: Node<'_>,
    module: Option<&str>,
    source: &str,
) -> Option<(String, String)> {
    let (path, alias) = if imported.kind() == "aliased_import" {
        (
            imported.child_by_field_name("name")?,
            imported.child_by_field_name("alias"),
        )
    } else {
        (imported, None)
    };
    let path = text(path, source);
    let alias = alias.map(|alias| text(alias, source));
    match (module, alias) {
        (Some(module), alias) => Some((
            alias.unwrap_or(path).to_string(),
            format!("{module}.{path}"),
        )),
        (None, Some(alias)) => Some((alias.to_string(), path.to_string())),
        (None, None) => {
            let head = path.split('.').next().unwrap_or(path);
            Some((head.to_string(), head.to_string()))
        }
    }
}

fn push_children<'t>(node: Node<'t>, place: Place, pending: &mut Pending<'t>) {
    for child in named_children(node) {
        pending.push((child, place));
    }
}

fn parameter_parts(parameters: Node<'_>) -> Vec<Node<'_>> {
    named_children(parameters)
        .into_iter()
        .flat_map(parts_that_run_at_definition)
        .collect()
}

fn parts_that_run_at_definition(parameter: Node<'_>) -> Vec<Node<'_>> {
    let fields: &[&str] = match parameter.kind() {
        "identifier"
        | "list_splat_pattern"
        | "dictionary_splat_pattern"
        | "keyword_separator"
        | "positional_separator" => &[],
        "typed_parameter" => &["type"],
        "default_parameter" => &["value"],
        "typed_default_parameter" => &["type", "value"],
        _ => return vec![parameter],
    };
    fields
        .iter()
        .filter_map(|field| parameter.child_by_field_name(field))
        .collect()
}
