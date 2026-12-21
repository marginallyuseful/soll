use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::syntax::{named_children, text};
use super::PythonTestLiteral;

const TEST_CLASS_PREFIX: &str = "Test";
const HOOK_PREFIX: &str = "pytest_";
const MODULE_GETATTR: &str = "__getattr__";
const DYNAMIC_ACCESS_NAMES: [&str; 11] = [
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
];

#[derive(Default)]
pub(super) struct TestTimeBodies {
    pub tests: Vec<PythonTestLiteral>,
    pub helpers: Vec<PythonTestLiteral>,
}

/// Returns the bodies of the test functions and helpers that no import-time code reaches, so they run after collection.
/// A reference is any identifier with the name of the body owner, so shadowing over-approximates it.
/// Dynamic access to the module reaches every body. A file with a syntax error or without a test function has no test-time body.
pub(super) fn test_time_bodies(
    root: Node<'_>,
    source: &str,
    test_bodies: Vec<PythonTestLiteral>,
) -> TestTimeBodies {
    if root.has_error() || test_bodies.is_empty() {
        return TestTimeBodies::default();
    }
    let mut collector = Collector {
        source,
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

struct Collector<'s> {
    source: &'s str,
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
                "decorated_definition" => {
                    self.reference_decorated_class(node, place);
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
