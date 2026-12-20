use soll_core::error::{Diagnostic, ErrorCode, LineColumn};
use soll_core::{ModuleSpecifier, Span, SymbolId};
use tree_sitter::Node;

use super::analysis::{ScopeKind, ScopeRef};
use super::imports::{import_shapes, ImportShape};
use super::loops::LoopPass;
use super::paths::PathValue;
use super::syntax::{is_comprehension, unwrap_parentheses};
use super::{
    Extractor, PythonModuleMark, PythonPathKind, PythonPathRef, PythonSite, PythonSiteClass,
    PythonSiteKind,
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
    Activate(Node<'t>, LoopPass<'t>),
    Deactivate(Node<'t>, LoopPass<'t>),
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
                Task::Activate(right, pass) => self.analysis.activate_loop_pass(right, &pass),
                Task::Deactivate(right, pass) => self.analysis.deactivate_loop_pass(right, &pass),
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
            "if_statement" | "elif_clause" => {
                return self.schedule_conditional(node, chain, visit, tasks)
            }
            "function_definition" | "lambda" => {
                return schedule_scoped(node, ScopeKind::Function, visit, tasks)
            }
            "class_definition" => return schedule_scoped(node, ScopeKind::Class, visit, tasks),
            _ if is_comprehension(node) => {
                return self.schedule_comprehension(node, visit, tasks);
            }
            "for_statement" => {
                if self.schedule_literal_loop(node, chain, visit, tasks) {
                    return;
                }
            }
            "call" => self.call(node, chain),
            "assignment" | "augmented_assignment" => self.assignment(node, chain),
            "delete_statement" => self.delete(node),
            _ => {}
        }
        schedule_children(node, visit, tasks);
    }

    fn schedule_comprehension(&self, node: Node<'t>, visit: Visit, tasks: &mut Vec<Task<'t>>) {
        let scope = ScopeRef {
            node,
            kind: ScopeKind::Comprehension,
        };
        let clause = first_clause_of(node);
        let right = clause.and_then(|clause| clause.child_by_field_name("right"));
        let passes =
            clause.and_then(|clause| self.analysis.literal_loop_passes(clause, node, scope));
        let (Some(right), Some(passes)) = (right, passes) else {
            return schedule_scoped(node, ScopeKind::Comprehension, visit, tasks);
        };
        for pass in passes.into_iter().rev() {
            tasks.push(Task::Deactivate(right, pass.clone()));
            schedule_scoped(node, ScopeKind::Comprehension, visit, tasks);
            tasks.push(Task::Activate(right, pass));
        }
    }

    fn schedule_literal_loop(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        visit: Visit,
        tasks: &mut Vec<Task<'t>>,
    ) -> bool {
        let (Some(right), Some(body), Some(scope)) = (
            node.child_by_field_name("right"),
            node.child_by_field_name("body"),
            chain.last(),
        ) else {
            return false;
        };
        let Some(passes) = self.analysis.literal_loop_passes(node, body, *scope) else {
            return false;
        };
        for child in children_of(node).into_iter().rev() {
            if child != body {
                tasks.push(Task::Node(child, visit));
                continue;
            }
            for pass in passes.iter().rev() {
                tasks.push(Task::Deactivate(right, pass.clone()));
                tasks.push(Task::Node(body, visit));
                tasks.push(Task::Activate(right, pass.clone()));
            }
        }
        true
    }

    fn schedule_conditional(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        visit: Visit,
        tasks: &mut Vec<Task<'t>>,
    ) {
        let consequence = node.child_by_field_name("consequence");
        let guarded = node
            .child_by_field_name("condition")
            .is_some_and(|condition| {
                self.analysis
                    .is_typing_flag(unwrap_parentheses(condition), chain)
            });
        for child in children_of(node).into_iter().rev() {
            let child_visit = Visit {
                type_only: visit.type_only || (guarded && Some(child) == consequence),
                ..visit
            };
            tasks.push(Task::Node(child, child_visit));
        }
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
        let span = span_of(statement);
        for shape in import_shapes(statement, self.analysis.source) {
            self.push_import(&shape, type_only, false, span);
        }
    }

    pub(super) fn push_import(
        &mut self,
        shape: &ImportShape,
        type_only: bool,
        is_dynamic: bool,
        span: Span,
    ) {
        let specifier = ModuleSpecifier::new(self.interner.intern(&shape.module));
        let names = shape
            .names
            .iter()
            .map(|(imported, local)| ImportedName {
                local: SymbolId::new(self.interner.intern(local)),
                imported: SymbolId::new(self.interner.intern(imported)),
            })
            .collect();
        let namespace = shape
            .namespace
            .as_deref()
            .map(|name| SymbolId::new(self.interner.intern(name)));
        self.imports.push(ImportRecord {
            specifier,
            names,
            default: None,
            namespace,
            is_type_only: type_only,
            all_specifiers_type: false,
            is_side_effect: false,
            is_dynamic,
            span,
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
            all_specifiers_type: false,
            is_side_effect: false,
            is_dynamic: true,
            span: span_of(node),
        });
    }

    pub(super) fn push_main_module(&mut self, module: &str, node: Node<'t>) {
        let mark = module_mark(module, node);
        if self.main_modules.contains(&mark) {
            return;
        }
        self.push_dynamic(module, node);
        self.main_modules.push(mark);
    }

    pub(super) fn push_session_plugin(&mut self, module: &str, node: Node<'t>) {
        self.push_dynamic(module, node);
        let mark = module_mark(module, node);
        self.session_plugins.push(mark);
    }

    pub(super) fn push_site(
        &mut self,
        node: Node<'t>,
        kind: PythonSiteKind,
        class: Option<PythonSiteClass>,
    ) {
        let span = span_of(node);
        let position = node.start_position();
        let site = PythonSite {
            kind,
            class,
            start: span.start,
            end: span.end,
            line: position.row as u32 + 1,
            column: position.column as u32 + 1,
        };
        if !self.sites.contains(&site) {
            self.sites.push(site);
        }
    }

    pub(super) fn push_path_ref(&mut self, node: Node<'t>, kind: PythonPathKind, path: &PathValue) {
        let span = span_of(node);
        let reference = PythonPathRef {
            kind,
            anchor: path.anchor.clone(),
            path: path.relative_path(),
            start: span.start,
            end: span.end,
        };
        if !self.path_refs.contains(&reference) {
            self.path_refs.push(reference);
        }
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
    let scope = ScopeRef { node, kind };
    let first_clause = if kind == ScopeKind::Comprehension {
        first_clause_of(node)
    } else {
        None
    };
    let first_iterable = first_clause.and_then(|clause| clause.child_by_field_name("right"));
    for child in children_of(node).into_iter().rev() {
        if Some(child) == first_clause {
            for part in children_of(child).into_iter().rev() {
                if Some(part) == first_iterable {
                    tasks.push(Task::Node(part, visit));
                } else {
                    tasks.push(Task::PopScope);
                    tasks.push(Task::Node(part, visit));
                    tasks.push(Task::PushScope(scope));
                }
            }
        } else if kind == ScopeKind::Comprehension || Some(child) == body {
            tasks.push(Task::PopScope);
            tasks.push(Task::Node(child, visit));
            tasks.push(Task::PushScope(scope));
        } else {
            tasks.push(Task::Node(child, visit));
        }
    }
}

fn first_clause_of(comprehension: Node<'_>) -> Option<Node<'_>> {
    children_of(comprehension)
        .into_iter()
        .find(|child| child.kind() == "for_in_clause")
}

fn module_mark(module: &str, node: Node<'_>) -> PythonModuleMark {
    let span = span_of(node);
    PythonModuleMark {
        module: module.to_string(),
        start: span.start,
        end: span.end,
    }
}

pub(super) fn span_of(node: Node<'_>) -> Span {
    Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    }
}
