use soll_core::error::{Diagnostic, ErrorCode, LineColumn};
use soll_core::{ModuleSpecifier, Span, SymbolId};
use tree_sitter::Node;

use super::analysis::{ScopeKind, ScopeRef};
use super::paths::PathValue;
use super::syntax::{field_children, is_comprehension, named_children, text, unwrap_parentheses};
use super::{
    Extractor, PythonPathKind, PythonPathRef, PythonSite, PythonSiteClass, PythonSiteKind,
};
use crate::types::{ImportRecord, ImportedName};

#[derive(Clone, Copy)]
pub(super) struct Visit {
    type_only: bool,
    in_error: bool,
}

enum Task<'t> {
    Node(Node<'t>, Visit),
    PushScope(ScopeRef<'t>),
    PopScope,
}

impl<'t> Extractor<'_, 't> {
    pub(super) fn run(&mut self, root: Node<'t>) {
        let mut chain = vec![ScopeRef {
            node: root,
            kind: ScopeKind::Module,
        }];
        let start = Visit {
            type_only: false,
            in_error: false,
        };
        let mut tasks = vec![Task::Node(root, start)];
        while let Some(task) = tasks.pop() {
            match task {
                Task::PushScope(scope) => chain.push(scope),
                Task::PopScope => {
                    chain.pop();
                }
                Task::Node(node, visit) => self.visit(node, &chain, visit, &mut tasks),
            }
        }
    }

    fn visit(
        &mut self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        visit: Visit,
        tasks: &mut Vec<Task<'t>>,
    ) {
        let mut visit = visit;
        if node.is_missing() {
            if !visit.in_error {
                self.report(node, &format!("missing {}", node.kind()));
            }
            return;
        }
        if node.is_error() {
            if !visit.in_error {
                self.report(node, "syntax error");
            }
            visit.in_error = true;
        }
        match node.kind() {
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                self.static_import(node, visit.type_only);
                return;
            }
            "if_statement" | "elif_clause" => return self.schedule_conditional(node, visit, tasks),
            "function_definition" | "lambda" => {
                return schedule_scoped(node, ScopeKind::Function, visit, tasks)
            }
            "class_definition" => return schedule_scoped(node, ScopeKind::Class, visit, tasks),
            _ if is_comprehension(node) => {
                return schedule_scoped(node, ScopeKind::Comprehension, visit, tasks)
            }
            "call" => self.call(node, chain),
            "assignment" | "augmented_assignment" => self.assignment(node, chain),
            "delete_statement" => self.delete(node),
            _ => {}
        }
        schedule_children(node, visit, tasks);
    }

    fn schedule_conditional(&self, node: Node<'t>, visit: Visit, tasks: &mut Vec<Task<'t>>) {
        let consequence = node.child_by_field_name("consequence");
        let guarded = node
            .child_by_field_name("condition")
            .is_some_and(|condition| self.is_type_checking(condition));
        for child in children_of(node).into_iter().rev() {
            let child_visit = Visit {
                type_only: visit.type_only || (guarded && Some(child) == consequence),
                ..visit
            };
            tasks.push(Task::Node(child, child_visit));
        }
    }

    fn is_type_checking(&self, condition: Node<'t>) -> bool {
        let condition = unwrap_parentheses(condition);
        let name = match condition.kind() {
            "identifier" => Some(condition),
            "attribute" => condition.child_by_field_name("attribute"),
            _ => None,
        };
        name.is_some_and(|name| text(name, self.analysis.source) == "TYPE_CHECKING")
    }

    fn report(&mut self, node: Node<'t>, message: &str) {
        let position = node.start_position();
        self.diagnostics.push(
            Diagnostic::new(ErrorCode::ParseError, message)
                .with_file(self.path)
                .with_span(span_of(node))
                .with_location(LineColumn {
                    line: position.row as u32 + 1,
                    column: position.column as u32 + 1,
                }),
        );
    }

    fn static_import(&mut self, statement: Node<'t>, type_only: bool) {
        let source = self.analysis.source;
        let names = field_children(statement, "name");
        if statement.kind() == "import_statement" {
            for name in names {
                let (module, bound) = match name.kind() {
                    "dotted_name" => {
                        let module = compact(text(name, source));
                        let first = module.split('.').next().unwrap_or("").to_string();
                        (module, first)
                    }
                    "aliased_import" => match (
                        name.child_by_field_name("name"),
                        name.child_by_field_name("alias"),
                    ) {
                        (Some(module), Some(alias)) => (
                            compact(text(module, source)),
                            text(alias, source).to_string(),
                        ),
                        _ => continue,
                    },
                    _ => continue,
                };
                self.push_import(&module, &[], Some(&bound), type_only, statement);
            }
            return;
        }
        let module = match statement.kind() {
            "future_import_statement" => "__future__".to_string(),
            _ => match statement.child_by_field_name("module_name") {
                Some(module) => compact(text(module, source)),
                None => return,
            },
        };
        let mut bindings: Vec<(String, String)> = Vec::new();
        for name in names {
            match name.kind() {
                "dotted_name" => {
                    let imported = compact(text(name, source));
                    bindings.push((imported.clone(), imported));
                }
                "aliased_import" => {
                    if let (Some(imported), Some(alias)) = (
                        name.child_by_field_name("name"),
                        name.child_by_field_name("alias"),
                    ) {
                        bindings.push((
                            compact(text(imported, source)),
                            text(alias, source).to_string(),
                        ));
                    }
                }
                _ => {}
            }
        }
        let has_wildcard = named_children(statement)
            .iter()
            .any(|child| child.kind() == "wildcard_import");
        let namespace = has_wildcard.then_some("*");
        self.push_import(&module, &bindings, namespace, type_only, statement);
    }

    fn push_import(
        &mut self,
        specifier: &str,
        names: &[(String, String)],
        namespace: Option<&str>,
        type_only: bool,
        node: Node<'t>,
    ) {
        let specifier = ModuleSpecifier::new(self.interner.intern(specifier));
        let names = names
            .iter()
            .map(|(imported, local)| ImportedName {
                local: SymbolId::new(self.interner.intern(local)),
                imported: SymbolId::new(self.interner.intern(imported)),
            })
            .collect();
        let namespace = namespace.map(|name| SymbolId::new(self.interner.intern(name)));
        self.imports.push(ImportRecord {
            specifier,
            names,
            default: None,
            namespace,
            is_type_only: type_only,
            is_side_effect: false,
            is_dynamic: false,
            span: span_of(node),
        });
    }

    pub(super) fn push_dynamic(&mut self, specifier: &str, node: Node<'t>) {
        let specifier = ModuleSpecifier::new(self.interner.intern(specifier));
        self.imports.push(ImportRecord {
            specifier,
            names: Vec::new(),
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            is_dynamic: true,
            span: span_of(node),
        });
    }

    pub(super) fn push_site(
        &mut self,
        node: Node<'t>,
        kind: PythonSiteKind,
        class: Option<PythonSiteClass>,
    ) {
        let span = span_of(node);
        let position = node.start_position();
        self.sites.push(PythonSite {
            kind,
            class,
            start: span.start,
            end: span.end,
            line: position.row as u32 + 1,
            column: position.column as u32 + 1,
        });
    }

    pub(super) fn push_path_ref(&mut self, node: Node<'t>, kind: PythonPathKind, path: &PathValue) {
        let span = span_of(node);
        self.path_refs.push(PythonPathRef {
            kind,
            anchor: path.anchor,
            path: path.relative_path(),
            start: span.start,
            end: span.end,
        });
    }
}

fn children_of(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn schedule_children<'t>(node: Node<'t>, visit: Visit, tasks: &mut Vec<Task<'t>>) {
    for child in children_of(node).into_iter().rev() {
        tasks.push(Task::Node(child, visit));
    }
}

fn schedule_scoped<'t>(node: Node<'t>, kind: ScopeKind, visit: Visit, tasks: &mut Vec<Task<'t>>) {
    let body = node.child_by_field_name("body");
    for child in children_of(node).into_iter().rev() {
        if kind == ScopeKind::Comprehension || Some(child) == body {
            tasks.push(Task::PopScope);
            tasks.push(Task::Node(child, visit));
            tasks.push(Task::PushScope(ScopeRef { node, kind }));
        } else {
            tasks.push(Task::Node(child, visit));
        }
    }
}

pub(super) fn span_of(node: Node<'_>) -> Span {
    Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    }
}

fn compact(raw: &str) -> String {
    raw.split_whitespace().collect()
}
