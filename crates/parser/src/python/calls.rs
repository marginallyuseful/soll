use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, Binding, ScopeRef};
use super::extract::span_of;
use super::imports::embedded_imports;
use super::literals::has_file_suffix;
use super::paths::{literal_path, PathEval, PathValue};
use super::resources::{files_anchor, is_as_file_function, is_files_function, is_package_reader};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::{
    Extractor, PythonBound, PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind,
    PythonStringTarget,
};

const OPENER_FUNCTIONS: &[(&[&str], &str)] = &[
    (&["gzip", "open"], "filename"),
    (&["bz2", "open"], "filename"),
    (&["lzma", "open"], "filename"),
    (&["codecs", "open"], "filename"),
    (&["tarfile", "open"], "name"),
    (&["zipfile", "ZipFile"], "file"),
    (&["Image", "open"], "fp"),
    (&["shutil", "copytree"], "src"),
    (&["shutil", "copy"], "src"),
    (&["shutil", "copy2"], "src"),
    (&["shutil", "copyfile"], "src"),
    (&["shutil", "unpack_archive"], "filename"),
];
const MOCKER_FIXTURES: &[&str] = &[
    "mocker",
    "class_mocker",
    "module_mocker",
    "package_mocker",
    "session_mocker",
];
const HOOK_LIST_MUTATORS: &[&str] = &["insert", "append", "extend", "remove", "pop", "clear"];
const SYS_MODULES_WRITERS: &[&str] = &["update", "setdefault", "pop"];

enum TargetCall {
    Always(&'static str),
    Dict,
    Multiple,
    Monkeypatch,
}

#[derive(Default)]
struct FromList {
    names: Vec<String>,
    computed: bool,
}

impl FromList {
    fn is_empty(&self) -> bool {
        self.names.is_empty() && !self.computed
    }
}

enum PathItem<'t> {
    Expression(Node<'t>),
    Opaque,
}

impl<'t> Extractor<'_, 't> {
    pub(super) fn call(&mut self, call: Node<'t>, chain: &[ScopeRef<'t>]) {
        if self.suppressed.contains(&call.id()) {
            return;
        }
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        let args = Args::of(call, self.analysis.source);
        let names = self.analysis.dotted_names(function);
        let method = match &names {
            Some(names) => names.last().cloned(),
            None => self.method_name(function),
        };
        self.dynamic_import_call(call, method.as_deref(), &args, chain);
        self.named_import_call(call, names.as_deref(), &args, chain);
        self.string_target_call(call, function, names.as_deref(), &args, chain);
        self.reader_call(call, function, names.as_deref(), &args, chain);
        self.directory_scan_call(call, names.as_deref(), &args, chain);
        self.subprocess_call(call, names.as_deref(), &args, chain);
        self.exec_call(call, names.as_deref(), &args, chain);
        self.module_scan_call(call, function, names.as_deref(), chain);
        self.path_loader_call(call, method.as_deref(), &args, chain);
        self.sys_path_call(call, function, &args, chain);
        self.path_function_call(call, function, names.as_deref(), &args, chain);
        self.import_hook_call(call, function);
        self.sys_modules_call(call, function, &args);
        self.package_reader_call(call, names.as_deref(), &args, chain);
        self.chdir_call(call, function, &args, chain);
        self.temporary_write_call(call, function, &args, chain);
        self.pytest_plugins_call(call, function, &args, chain);
        self.path_arguments(call, &args, chain);
    }

    fn path_arguments(&mut self, call: Node<'t>, args: &Args<'t>, chain: &[ScopeRef<'t>]) {
        let span = span_of(call);
        let builds_a_path = self.analysis.eval_path(call, chain, 0) != PathEval::Unknown;
        let is_handled = self
            .path_refs
            .iter()
            .map(|reference| reference.start)
            .chain(self.sites.iter().map(|site| site.start))
            .any(|start| start == span.start);
        if builds_a_path || is_handled {
            return;
        }
        for argument in args.values() {
            let Some(path) = self.argument_path(argument, chain) else {
                continue;
            };
            self.push_path_ref(call, PythonPathKind::FileRead, &path);
        }
    }

    fn argument_path(&self, argument: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<PathValue> {
        if argument.kind() == "string" {
            let literal = self.analysis.const_string(argument, chain, 0)?;
            let looks_like_a_path =
                !literal.contains([' ', '\t', '\n', '*', '?', '[']) && names_a_file(&literal);
            return match literal_path(&literal) {
                PathEval::Repo(path)
                    if looks_like_a_path && !path.is_directory_of_the_file_or_an_ancestor() =>
                {
                    Some(path)
                }
                _ => None,
            };
        }
        match self.analysis.eval_path(argument, chain, 0) {
            PathEval::Repo(path)
                if !path.is_directory_of_the_file_or_an_ancestor()
                    && (path.anchor != PythonPathAnchor::Cwd
                        || names_a_file(&path.relative_path())) =>
            {
                Some(path)
            }
            _ => None,
        }
    }

    pub(super) fn assignment(&mut self, node: Node<'t>, chain: &[ScopeRef<'t>]) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let right = node.child_by_field_name("right");
        if self.is_sys_path_target(left) {
            if let Some(right) = right {
                self.sys_path_edit(node, right, true, chain);
            }
        }
        if self.is_sys_modules_target(left) {
            self.push_site(node, PythonSiteKind::SysModulesWrite, None);
        }
        if self.is_import_hook_target(left) {
            self.push_site(node, PythonSiteKind::SysPathEdit, None);
        }
        let declares_plugins = left.kind() == "identifier"
            && text(left, self.analysis.source) == "pytest_plugins"
            && chain.len() == 1;
        if let (true, Some(right)) = (declares_plugins, right) {
            self.pytest_plugins(node, right, chain);
        }
    }

    pub(super) fn delete(&mut self, node: Node<'t>) {
        for target in named_children(node) {
            let targets = match target.kind() {
                "expression_list" => named_children(target),
                _ => vec![target],
            };
            for target in targets {
                if self.is_sys_modules_target(target) {
                    self.push_site(node, PythonSiteKind::SysModulesWrite, None);
                }
                if self.is_import_hook_target(target) {
                    self.push_site(node, PythonSiteKind::SysPathEdit, None);
                }
            }
        }
    }

    fn method_name(&self, function: Node<'t>) -> Option<String> {
        let name = match function.kind() {
            "identifier" => Some(function),
            "attribute" => function.child_by_field_name("attribute"),
            _ => None,
        };
        name.map(|name| text(name, self.analysis.source).to_string())
    }

    pub(super) fn param_class(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> PythonSiteClass {
        self.analysis.param_class(&[node], chain)
    }

    fn dynamic_import_call(
        &mut self,
        call: Node<'t>,
        method: Option<&str>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        match method {
            Some("import_module") => self.import_module(call, args, chain),
            Some("__import__") => {
                let Some(dots) = self.dunder_import_dots(args) else {
                    self.push_site(
                        call,
                        PythonSiteKind::ComputedImport,
                        Some(PythonSiteClass::Unbounded),
                    );
                    return;
                };
                let from_list = self.fromlist_of(args.get(3, "fromlist"), chain);
                self.dunder_import(call, args.get(0, "name"), &dots, &from_list, chain);
            }
            Some("importorskip") => self.module_or_site(call, args.get(0, "modname"), chain),
            Some("run_module") => match args.get(0, "mod_name") {
                Some(name) => match self.analysis.const_string(name, chain, 0) {
                    Some(module) => self.push_main_module(&module, call),
                    None => {
                        let class = self.analysis.module_name_class(name, chain);
                        self.push_site(call, PythonSiteKind::ComputedMainModule, Some(class));
                    }
                },
                None => self.push_site(
                    call,
                    PythonSiteKind::ComputedMainModule,
                    Some(PythonSiteClass::Unbounded),
                ),
            },
            _ => {}
        }
    }

    fn named_import_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(names) = names else {
            return;
        };
        if ends_with(names, &["util", "find_spec"]) {
            self.import_module(call, args, chain);
        } else if ends_with(names, &["pkgutil", "resolve_name"]) {
            self.resolve_name(call, args.get(0, "name"), chain);
        } else if is_files_function(names) {
            self.resource_package(call, files_anchor(args), chain);
        } else if is_entry_point_lookup(names) {
            self.push_site(
                call,
                PythonSiteKind::ComputedImport,
                Some(PythonSiteClass::Unbounded),
            );
        }
    }

    fn resolve_name(&mut self, call: Node<'t>, name: Option<Node<'t>>, chain: &[ScopeRef<'t>]) {
        let Some(name) = name else {
            self.push_site(
                call,
                PythonSiteKind::ComputedImport,
                Some(PythonSiteClass::Unbounded),
            );
            return;
        };
        match self.analysis.const_string(name, chain, 0) {
            Some(target) => match target.split_once(':') {
                Some((module, _)) => self.push_dynamic(module, call),
                None => {
                    for prefix in dotted_prefixes(&target) {
                        self.push_dynamic(&prefix, call);
                    }
                }
            },
            None => {
                let class = self.analysis.module_name_class(name, chain);
                self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            }
        }
    }

    pub(super) fn resource_package(
        &mut self,
        call: Node<'t>,
        package: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(package) = package else {
            return;
        };
        match self.analysis.const_string(package, chain, 0) {
            Some(module) => self.push_dynamic(&module, call),
            None if self.is_module_reference(package, chain) => {}
            None => {
                let class = self.analysis.module_name_class(package, chain);
                self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            }
        }
    }

    fn is_module_reference(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        self.is_identifier(node, "__name__")
            || self.is_identifier(node, "__package__")
            || self
                .analysis
                .imported_module(node, chain)
                .is_some_and(|module| !module.from_import)
    }

    fn fromlist_of(&self, node: Option<Node<'t>>, chain: &[ScopeRef<'t>]) -> FromList {
        let Some(node) = node.map(unwrap_parentheses) else {
            return FromList::default();
        };
        if node.kind() == "none" {
            return FromList::default();
        }
        let Some(items) = self.analysis.literal_items(node, chain, 0) else {
            return FromList {
                names: Vec::new(),
                computed: true,
            };
        };
        let mut from_list = FromList::default();
        for item in items {
            match self.analysis.const_string(item, chain, 0) {
                Some(name) if name.is_empty() => {}
                Some(name) if name != "*" => from_list.names.push(name),
                _ => from_list.computed = true,
            }
        }
        from_list
    }

    fn dunder_import_dots(&self, args: &Args<'t>) -> Option<String> {
        let Some(level) = args.get(4, "level") else {
            return Some(String::new());
        };
        let level: usize = text(unwrap_parentheses(level), self.analysis.source)
            .parse()
            .ok()?;
        let module_globals = args
            .get(1, "globals")
            .is_some_and(|globals| self.is_globals_call(globals));
        match level {
            0 => Some(String::new()),
            _ if module_globals => Some(".".repeat(level)),
            _ => None,
        }
    }

    fn is_globals_call(&self, node: Node<'t>) -> bool {
        let node = unwrap_parentheses(node);
        node.kind() == "call"
            && node
                .child_by_field_name("function")
                .is_some_and(|function| self.is_identifier(function, "globals"))
            && Args::of(node, self.analysis.source).positional_count() == 0
    }

    fn dunder_import(
        &mut self,
        call: Node<'t>,
        name: Option<Node<'t>>,
        dots: &str,
        from_list: &FromList,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(name) = name else {
            self.push_site(
                call,
                PythonSiteKind::ComputedImport,
                Some(PythonSiteClass::Unbounded),
            );
            return;
        };
        let Some(literal) = self.analysis.const_string(name, chain, 0) else {
            let class = self.analysis.module_name_class(name, chain);
            let keeps_bound = dots.is_empty()
                && (from_list.is_empty()
                    || matches!(class, PythonSiteClass::Bounded(PythonBound::Prefix(_))));
            let class = if keeps_bound {
                class
            } else {
                PythonSiteClass::Unbounded
            };
            self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            return;
        };
        let module = format!("{dots}{literal}");
        let separator = if literal.is_empty() { "" } else { "." };
        self.push_dynamic(&module, call);
        for submodule in &from_list.names {
            self.push_dynamic(&format!("{module}{separator}{submodule}"), call);
        }
        if from_list.computed {
            let class =
                PythonSiteClass::Bounded(PythonBound::Prefix(format!("{module}{separator}")));
            self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
        }
    }

    fn module_or_site(&mut self, call: Node<'t>, name: Option<Node<'t>>, chain: &[ScopeRef<'t>]) {
        let Some(name) = name else {
            self.push_site(
                call,
                PythonSiteKind::ComputedImport,
                Some(PythonSiteClass::Unbounded),
            );
            return;
        };
        match self.analysis.const_string(name, chain, 0) {
            Some(module) => self.push_dynamic(&module, call),
            None => {
                let class = self.analysis.module_name_class(name, chain);
                self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            }
        }
    }

    fn import_module(&mut self, call: Node<'t>, args: &Args<'t>, chain: &[ScopeRef<'t>]) {
        let Some(name) = args.get(0, "name") else {
            self.push_site(
                call,
                PythonSiteKind::ComputedImport,
                Some(PythonSiteClass::Unbounded),
            );
            return;
        };
        let package = args.get(1, "package").map(unwrap_parentheses);
        match self.analysis.const_string(name, chain, 0) {
            Some(module) if !module.starts_with('.') => self.push_dynamic(&module, call),
            Some(module) => self.relative_import_module(call, &module, package, chain),
            None => {
                let class = self.computed_import_class(name, package, chain);
                self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            }
        }
    }

    fn relative_import_module(
        &mut self,
        call: Node<'t>,
        module: &str,
        package: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        let unresolved = |this: &mut Self, class: PythonSiteClass| {
            this.push_site(call, PythonSiteKind::ComputedImport, Some(class));
        };
        let Some(package) = package.filter(|package| package.kind() != "none") else {
            self.push_dynamic(module, call);
            return;
        };
        if self.is_identifier(package, "__package__") {
            self.push_dynamic(module, call);
        } else if self.is_identifier(package, "__name__") {
            if self.analysis.is_init {
                self.push_dynamic(module, call);
            } else if let Some(sibling) = module
                .strip_prefix('.')
                .filter(|rest| rest.starts_with('.'))
            {
                self.push_dynamic(sibling, call);
            } else {
                unresolved(self, PythonSiteClass::Unbounded);
            }
        } else if let Some(anchor) = self.analysis.const_string(package, chain, 0) {
            match resolve_relative(module, &anchor) {
                Some(absolute) => self.push_dynamic(&absolute, call),
                None => unresolved(self, PythonSiteClass::Unbounded),
            }
        } else {
            let class = self.param_class(package, chain);
            unresolved(self, class);
        }
    }

    fn computed_import_class(
        &self,
        name: Node<'t>,
        package: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) -> PythonSiteClass {
        let dots = self
            .analysis
            .string_prefix(name, chain, 0)
            .map_or(0, |prefix| prefix.chars().take_while(|c| *c == '.').count());
        if dots == 0 {
            return self.analysis.module_name_class(name, chain);
        }
        let Some(package) = package.filter(|package| package.kind() != "none") else {
            return self.param_class(name, chain);
        };
        let anchored_here = self.is_identifier(package, "__package__")
            || (self.is_identifier(package, "__name__") && self.analysis.is_init);
        if anchored_here {
            return match dots {
                1 => PythonSiteClass::Bounded(PythonBound::Anchor("__package__".to_string())),
                _ => PythonSiteClass::Unbounded,
            };
        }
        match self.analysis.const_string(package, chain, 0) {
            Some(anchor) => resolve_relative(&".".repeat(dots), &anchor)
                .map_or(PythonSiteClass::Unbounded, |parent| {
                    PythonSiteClass::Bounded(PythonBound::Anchor(parent))
                }),
            None => self.analysis.param_class(&[name, package], chain),
        }
    }

    fn is_identifier(&self, node: Node<'t>, name: &str) -> bool {
        node.kind() == "identifier" && text(node, self.analysis.source) == name
    }

    fn pytest_plugins(&mut self, statement: Node<'t>, value: Node<'t>, chain: &[ScopeRef<'t>]) {
        if let Some(modules) = self.analysis.const_string(value, chain, 0) {
            for module in modules.split(',').filter(|module| !module.is_empty()) {
                self.push_session_plugin(module, statement);
            }
            return;
        }
        let items = self
            .analysis
            .literal_items(value, chain, 0)
            .unwrap_or_else(|| vec![value]);
        self.session_plugin_items(statement, &items, chain);
    }

    fn session_plugin_items(
        &mut self,
        statement: Node<'t>,
        items: &[Node<'t>],
        chain: &[ScopeRef<'t>],
    ) {
        for item in items {
            match self.analysis.const_string(*item, chain, 0) {
                Some(module) => self.push_session_plugin(&module, statement),
                None => {
                    let class = self.analysis.module_name_class(*item, chain);
                    self.push_site(statement, PythonSiteKind::ComputedImport, Some(class));
                }
            }
        }
    }

    fn pytest_plugins_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let edits_plugins = chain.len() == 1
            && function.kind() == "attribute"
            && function
                .child_by_field_name("object")
                .is_some_and(|object| self.is_identifier(object, "pytest_plugins"));
        if !edits_plugins {
            return;
        }
        let items = match self.method_name(function).as_deref() {
            Some("append") => args.get(0, "object").map(|item| vec![item]),
            Some("insert") => args.get(1, "object").map(|item| vec![item]),
            Some("extend") => args.get(0, "iterable").map(|iterable| {
                self.analysis
                    .literal_items(iterable, chain, 0)
                    .unwrap_or_else(|| vec![iterable])
            }),
            _ => None,
        };
        if let Some(items) = items {
            self.session_plugin_items(call, &items, chain);
        }
    }

    fn chdir_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let receiver = function.child_by_field_name("object");
        let target = match self.directory_method(function, chain).as_deref() {
            Some("chdir") => args.get(0, "path").or(receiver),
            Some("fchdir") => args.get(0, "fd"),
            Some("as_cwd") => receiver,
            _ => None,
        };
        let Some(target) = target else {
            return;
        };
        let keeps_the_directory = match self.analysis.eval_path(target, chain, 0) {
            PathEval::External => true,
            PathEval::Repo(directory) => directory.is_the_working_directory(),
            PathEval::Unknown => false,
        };
        if !keeps_the_directory {
            let class = self.param_class(target, chain);
            self.push_site(call, PythonSiteKind::ReaderUnresolved, Some(class));
        }
    }

    fn temporary_write_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let receiver = function.child_by_field_name("object");
        let is_write = matches!(
            self.method_name(function).as_deref(),
            Some("write_text" | "write_bytes")
        );
        let writes_a_repository_path = is_write
            && receiver.is_some_and(|receiver| {
                self.analysis.eval_path(receiver, chain, 0) == PathEval::External
            })
            && args
                .values()
                .any(|argument| self.analysis.has_repository_path(argument, chain));
        if writes_a_repository_path
            || self.analysis.writes_a_path_text(call, chain)
            || self.analysis.sends_a_path_text_to_a_process(call, chain)
        {
            self.push_site(
                call,
                PythonSiteKind::ReaderUnresolved,
                Some(PythonSiteClass::Unbounded),
            );
        }
    }

    fn directory_method(&self, function: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<String> {
        match function.kind() {
            "call" => self.getattr_name(function, chain),
            "identifier" => match self
                .analysis
                .lookup(text(function, self.analysis.source), chain)
            {
                Some((_, [Binding::Assign(value)])) if value.kind() == "attribute" => {
                    self.method_name(*value)
                }
                _ => self.method_name(function),
            },
            _ => self.method_name(function),
        }
    }

    fn getattr_name(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<String> {
        let callee = call.child_by_field_name("function")?;
        if callee.kind() != "identifier" || text(callee, self.analysis.source) != "getattr" {
            return None;
        }
        let args = Args::of(call, self.analysis.source);
        self.analysis.const_string(args.get(1, "name")?, chain, 0)
    }

    fn target_call(&self, function: Node<'t>, names: Option<&[String]>) -> Option<TargetCall> {
        if let Some(names) = names {
            if is_exactly(names, &["patch"])
                || ends_with(names, &["mock", "patch"])
                || MOCKER_FIXTURES
                    .iter()
                    .any(|fixture| ends_with(names, &[fixture, "patch"]))
            {
                return Some(TargetCall::Always("target"));
            }
            if ends_with(names, &["patch", "dict"]) {
                return Some(TargetCall::Dict);
            }
            if ends_with(names, &["patch", "multiple"]) {
                return Some(TargetCall::Multiple);
            }
        }
        let method = self.method_name(function)?;
        (function.kind() == "attribute" && (method == "setattr" || method == "delattr"))
            .then_some(TargetCall::Monkeypatch)
    }

    fn string_target_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(kind) = self.target_call(function, names) else {
            return;
        };
        let keyword = match kind {
            TargetCall::Always(keyword) => keyword,
            TargetCall::Dict => "in_dict",
            TargetCall::Multiple => "target",
            TargetCall::Monkeypatch => "target",
        };
        let first = args.get(0, keyword);
        let literal = first.and_then(|node| self.analysis.const_string(node, chain, 0));
        match (first, literal) {
            (Some(node), Some(target)) if target.contains('.') => {
                let span = span_of(node);
                let is_sys_modules = target == "sys.modules";
                self.string_targets.push(PythonStringTarget {
                    target,
                    start: span.start,
                    end: span.end,
                });
                if is_sys_modules && matches!(kind, TargetCall::Dict) {
                    self.push_site(call, PythonSiteKind::SysModulesWrite, None);
                }
            }
            (_, None) if matches!(kind, TargetCall::Always(_)) => {
                self.push_site(call, PythonSiteKind::ComputedTarget, None);
            }
            (Some(node), None) if matches!(kind, TargetCall::Dict) && self.is_sys_modules(node) => {
                self.push_site(call, PythonSiteKind::SysModulesWrite, None);
            }
            (Some(node), None)
                if matches!(kind, TargetCall::Dict | TargetCall::Multiple)
                    && self.analysis.is_string_shaped(node, chain, 0) =>
            {
                self.push_site(call, PythonSiteKind::ComputedTarget, None);
            }
            (Some(_), None)
                if matches!(kind, TargetCall::Monkeypatch)
                    && self.monkeypatch_takes_a_string_target(function, args) =>
            {
                self.push_site(call, PythonSiteKind::ComputedTarget, None);
            }
            _ => {}
        }
    }

    fn monkeypatch_takes_a_string_target(&self, function: Node<'t>, args: &Args<'t>) -> bool {
        match self.method_name(function).as_deref() {
            Some("setattr") => args.positional_count() == 2 && !args.has_keyword("value"),
            Some("delattr") => args.positional_count() == 1 && !args.has_keyword("name"),
            _ => false,
        }
    }

    pub(super) fn record_path(
        &mut self,
        call: Node<'t>,
        evaluated: PathEval,
        kind: PythonPathKind,
        site: PythonSiteKind,
        source: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        match evaluated {
            PathEval::Repo(path) => self.push_path_ref(call, kind, &path),
            PathEval::External => {}
            PathEval::Unknown => {
                let class = source.map_or(PythonSiteClass::Unbounded, |node| {
                    self.param_class(node, chain)
                });
                self.push_site(call, site, Some(class));
            }
        }
    }

    pub(super) fn path_argument(
        &mut self,
        call: Node<'t>,
        argument: Option<Node<'t>>,
        kind: PythonPathKind,
        site: PythonSiteKind,
        chain: &[ScopeRef<'t>],
    ) {
        let evaluated = argument.map_or(PathEval::Unknown, |node| {
            self.analysis.eval_path(node, chain, 0)
        });
        self.record_path(call, evaluated, kind, site, argument, chain);
    }

    fn reader_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let read = |this: &mut Self, argument: Option<Node<'t>>| {
            this.path_argument(
                call,
                argument,
                PythonPathKind::FileRead,
                PythonSiteKind::ReaderUnresolved,
                chain,
            );
        };
        if let Some(names) = names {
            if is_package_reader(names) {
                return;
            }
            if is_as_file_function(names) {
                return read(self, args.get(0, "path"));
            }
            if is_exactly(names, &["open"]) || ends_with(names, &["io", "open"]) {
                return read(self, args.get(0, "file"));
            }
            if ends_with(names, &["os", "open"]) {
                return read(self, args.get(0, "path"));
            }
            if ends_with(names, &["numpy", "load"]) {
                return read(self, args.get(0, "file"));
            }
            if ends_with(names, &["pandas", "read_csv"]) {
                return read(self, args.get(0, "filepath_or_buffer"));
            }
            if let Some((_, keyword)) = OPENER_FUNCTIONS
                .iter()
                .find(|(suffix, _)| ends_with(names, suffix))
            {
                return read(self, args.get(0, keyword));
            }
        }
        if function.kind() != "attribute" {
            return;
        }
        let (Some(receiver), Some(method)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("attribute"),
        ) else {
            return;
        };
        match text(method, self.analysis.source) {
            "read_text" | "read_bytes" => read(self, Some(receiver)),
            "open" | "glob" | "rglob" | "iterdir" | "walk" => {
                let evaluated = self.analysis.eval_path(receiver, chain, 0);
                let is_unknown_object = evaluated == PathEval::Unknown
                    && !self.analysis.is_path_like(receiver, chain, 0);
                if !is_unknown_object {
                    self.record_path(
                        call,
                        evaluated,
                        PythonPathKind::FileRead,
                        PythonSiteKind::ReaderUnresolved,
                        Some(receiver),
                        chain,
                    );
                }
            }
            _ => {}
        }
    }

    fn directory_scan_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(names) = names else {
            return;
        };
        let is_pattern =
            ends_with(names, &["glob", "glob"]) || ends_with(names, &["glob", "iglob"]);
        let argument = if is_pattern {
            args.keyword("root_dir").or_else(|| args.get(0, "pathname"))
        } else if ends_with(names, &["os", "listdir"]) || ends_with(names, &["os", "scandir"]) {
            args.get(0, "path")
        } else if ends_with(names, &["os", "walk"]) {
            args.get(0, "top")
        } else {
            return;
        };
        let evaluated = argument.map_or_else(
            || literal_path("."),
            |node| self.analysis.eval_path(node, chain, 0),
        );
        let evaluated = if is_pattern && args.keyword("root_dir").is_none() {
            evaluated.without_wildcards()
        } else {
            evaluated
        };
        self.record_path(
            call,
            evaluated,
            PythonPathKind::FileRead,
            PythonSiteKind::ReaderUnresolved,
            argument,
            chain,
        );
    }

    fn path_loader_call(
        &mut self,
        call: Node<'t>,
        method: Option<&str>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let (argument, kind) = match method {
            Some("spec_from_file_location") => (
                args.get(1, "location"),
                PythonPathKind::SpecFromFileLocation,
            ),
            Some("SourceFileLoader") => (args.get(1, "path"), PythonPathKind::SpecFromFileLocation),
            Some("run_path") => (args.get(0, "path_name"), PythonPathKind::Runpy),
            _ => return,
        };
        self.path_argument(call, argument, kind, PythonSiteKind::ComputedPath, chain);
    }

    fn exec_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(names) = names else {
            return;
        };
        let builtin = match names {
            [name] => name.as_str(),
            [module, name] if module == "builtins" => name.as_str(),
            _ => return,
        };
        let keyword = match builtin {
            "exec" => "object",
            "eval" => "expression",
            "compile" => "source",
            _ => return,
        };
        let Some(argument) = args.get(0, keyword) else {
            self.push_site(call, PythonSiteKind::ExecOrEval, None);
            return;
        };
        if builtin == "exec" {
            let compiled = self.compiled_source(argument);
            let source = compiled.map_or(argument, |(_, source)| source);
            if let Some((reader, path)) = self.analysis.exec_source_path(source, chain) {
                if let Some((compile, _)) = compiled {
                    self.suppressed.insert(compile.id());
                }
                if self.analysis.eval_path(path, chain, 0) == PathEval::Unknown {
                    self.suppressed.insert(reader.id());
                    self.discard_reader_site(reader);
                    let class = self.param_class(path, chain);
                    self.push_site(call, PythonSiteKind::ComputedPath, Some(class));
                }
                return;
            }
        }
        match self.analysis.const_string(argument, chain, 0) {
            Some(code) => self.exec_literal(call, &code),
            None => self.push_site(call, PythonSiteKind::ExecOrEval, None),
        }
    }

    fn compiled_source(&self, node: Node<'t>) -> Option<(Node<'t>, Node<'t>)> {
        let compile = unwrap_parentheses(node);
        if compile.kind() != "call" {
            return None;
        }
        let names = self
            .analysis
            .dotted_names(compile.child_by_field_name("function")?)?;
        if !is_exactly(&names, &["compile"]) && !is_exactly(&names, &["builtins", "compile"]) {
            return None;
        }
        let source = Args::of(compile, self.analysis.source).get(0, "source")?;
        Some((compile, source))
    }

    fn discard_reader_site(&mut self, reader: Node<'t>) {
        let span = span_of(reader);
        self.sites.retain(|site| {
            !(site.kind == PythonSiteKind::ReaderUnresolved
                && site.start == span.start
                && site.end == span.end)
        });
    }

    fn exec_literal(&mut self, call: Node<'t>, code: &str) {
        let embedded = embedded_imports(code);
        let span = span_of(call);
        for shape in &embedded.shapes {
            self.push_import(shape, false, true, span);
        }
        if !embedded.parses_cleanly {
            self.push_site(call, PythonSiteKind::ExecOrEval, None);
        }
    }

    fn module_scan_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        names: Option<&[String]>,
        chain: &[ScopeRef<'t>],
    ) {
        let scans_by_name = names.is_some_and(|names| {
            ends_with(names, &["pkgutil", "iter_modules"])
                || ends_with(names, &["pkgutil", "walk_packages"])
                || is_exactly(names, &["iter_modules"])
                || is_exactly(names, &["walk_packages"])
                || ends_with(names, &["resources", "contents"])
                || ends_with(names, &["importlib_resources", "contents"])
        });
        let scans_directory = function.kind() == "attribute"
            && self.method_name(function).as_deref() == Some("iterdir")
            && function
                .child_by_field_name("object")
                .is_some_and(|object| self.analysis.is_resources_files(object, chain, 0));
        if scans_by_name || scans_directory {
            self.push_site(call, PythonSiteKind::ModuleScan, None);
        }
    }

    fn sys_path_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        if function.kind() != "attribute" {
            return;
        }
        let Some(object) = function.child_by_field_name("object") else {
            return;
        };
        if !self.is_dotted(object, &["sys", "path"]) {
            return;
        }
        let (value, is_collection) = match self.method_name(function).as_deref() {
            Some("insert") => (args.get(1, "object"), false),
            Some("append") => (args.get(0, "object"), false),
            Some("extend") => (args.get(0, "iterable"), true),
            _ => return,
        };
        match value {
            Some(value) => self.sys_path_edit(call, value, is_collection, chain),
            None => self.push_site(call, PythonSiteKind::SysPathEdit, None),
        }
    }

    fn path_function_call(
        &mut self,
        call: Node<'t>,
        function: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let value = if names.is_some_and(|names| ends_with(names, &["site", "addsitedir"])) {
            args.get(0, "sitedir")
        } else if function.kind() == "attribute"
            && self.method_name(function).as_deref() == Some("syspath_prepend")
        {
            args.get(0, "path")
        } else {
            return;
        };
        match value {
            Some(value) => self.sys_path_edit(call, value, false, chain),
            None => self.push_site(call, PythonSiteKind::SysPathEdit, None),
        }
    }

    fn import_hook_call(&mut self, call: Node<'t>, function: Node<'t>) {
        let edits_hooks = function.kind() == "attribute"
            && self
                .method_name(function)
                .is_some_and(|method| HOOK_LIST_MUTATORS.contains(&method.as_str()))
            && function
                .child_by_field_name("object")
                .is_some_and(|object| self.is_import_hook_list(object));
        if edits_hooks {
            self.push_site(call, PythonSiteKind::SysPathEdit, None);
        }
    }

    fn is_import_hook_list(&self, node: Node<'t>) -> bool {
        self.is_dotted(node, &["sys", "meta_path"]) || self.is_dotted(node, &["sys", "path_hooks"])
    }

    fn is_import_hook_target(&self, node: Node<'t>) -> bool {
        self.is_import_hook_list(node)
            || (node.kind() == "subscript"
                && node
                    .child_by_field_name("value")
                    .is_some_and(|value| self.is_import_hook_list(value)))
    }

    fn sys_path_edit(
        &mut self,
        node: Node<'t>,
        value: Node<'t>,
        is_collection: bool,
        chain: &[ScopeRef<'t>],
    ) {
        let items = if is_collection {
            self.sys_path_items(value, 0)
        } else {
            vec![PathItem::Expression(value)]
        };
        let mut unknown_classes = Vec::new();
        for item in items {
            match item {
                PathItem::Expression(expression) => {
                    match self.analysis.eval_path(expression, chain, 0) {
                        PathEval::Repo(path) => {
                            self.push_path_ref(node, PythonPathKind::SysPathInsert, &path)
                        }
                        PathEval::External => {}
                        PathEval::Unknown => unknown_classes
                            .push(self.analysis.fixture_param_class(expression, chain)),
                    }
                }
                PathItem::Opaque => unknown_classes.push(None),
            }
        }
        if unknown_classes.contains(&None) {
            self.push_site(node, PythonSiteKind::SysPathEdit, None);
            return;
        }
        unknown_classes.dedup();
        for class in unknown_classes {
            self.push_site(node, PythonSiteKind::SysPathEdit, class);
        }
    }

    fn sys_path_items(&self, node: Node<'t>, depth: usize) -> Vec<PathItem<'t>> {
        let node = unwrap_parentheses(node);
        if depth > 16 {
            return vec![PathItem::Opaque];
        }
        match node.kind() {
            "list" | "tuple" | "set" => named_children(node)
                .into_iter()
                .map(|element| match element.kind() {
                    "list_splat" => PathItem::Opaque,
                    _ => PathItem::Expression(element),
                })
                .collect(),
            "binary_operator" if self.analysis.operator_is(node, "+") => {
                let mut items = Vec::new();
                for side in ["left", "right"] {
                    match node.child_by_field_name(side) {
                        Some(operand) => items.extend(self.sys_path_items(operand, depth + 1)),
                        None => items.push(PathItem::Opaque),
                    }
                }
                items
            }
            _ if self.is_dotted(node, &["sys", "path"]) => Vec::new(),
            _ => vec![PathItem::Opaque],
        }
    }

    fn sys_modules_call(&mut self, call: Node<'t>, function: Node<'t>, args: &Args<'t>) {
        if function.kind() != "attribute" {
            return;
        }
        let Some(method) = self.method_name(function) else {
            return;
        };
        let writes_receiver = SYS_MODULES_WRITERS.contains(&method.as_str())
            && function
                .child_by_field_name("object")
                .is_some_and(|object| self.is_sys_modules(object));
        let writes_argument = (method == "setitem" || method == "delitem")
            && args
                .get(0, "dic")
                .is_some_and(|dic| self.is_sys_modules(dic));
        if writes_receiver || writes_argument {
            self.push_site(call, PythonSiteKind::SysModulesWrite, None);
        }
    }

    fn is_dotted(&self, node: Node<'t>, expected: &[&str]) -> bool {
        self.analysis
            .dotted_names(node)
            .is_some_and(|names| is_exactly(&names, expected))
    }

    fn is_sys_modules(&self, node: Node<'t>) -> bool {
        self.is_dotted(node, &["sys", "modules"])
    }

    fn is_subscript_of(&self, node: Node<'t>, expected: &[&str]) -> bool {
        node.kind() == "subscript"
            && node
                .child_by_field_name("value")
                .is_some_and(|value| self.is_dotted(value, expected))
    }

    fn is_sys_path_target(&self, node: Node<'t>) -> bool {
        self.is_dotted(node, &["sys", "path"]) || self.is_subscript_of(node, &["sys", "path"])
    }

    fn is_sys_modules_target(&self, node: Node<'t>) -> bool {
        self.is_sys_modules(node) || self.is_subscript_of(node, &["sys", "modules"])
    }
}

fn is_entry_point_lookup(names: &[String]) -> bool {
    ends_with(names, &["metadata", "entry_points"])
        || ends_with(names, &["importlib_metadata", "entry_points"])
        || ends_with(names, &["pkg_resources", "iter_entry_points"])
        || is_exactly(names, &["entry_points"])
        || is_exactly(names, &["iter_entry_points"])
}

fn dotted_prefixes(name: &str) -> Vec<String> {
    let segments: Vec<&str> = name.split('.').collect();
    (1..=segments.len())
        .map(|count| segments[..count].join("."))
        .collect()
}

fn resolve_relative(module: &str, package: &str) -> Option<String> {
    let dots = module.chars().take_while(|c| *c == '.').count();
    let rest = &module[dots..];
    let components: Vec<&str> = package.split('.').collect();
    let keep = components
        .len()
        .checked_sub(dots - 1)
        .filter(|keep| *keep > 0)?;
    let base = components[..keep].join(".");
    Some(if rest.is_empty() {
        base
    } else {
        format!("{base}.{rest}")
    })
}

fn names_a_file(path: &str) -> bool {
    path.contains('/') || has_file_suffix(path)
}
