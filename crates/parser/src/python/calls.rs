use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, ScopeRef};
use super::extract::span_of;
use super::imports::embedded_imports;
use super::paths::{literal_path, PathEval};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::{
    Extractor, PythonBound, PythonPathKind, PythonSiteClass, PythonSiteKind, PythonStringTarget,
};

const SUBPROCESS_FUNCTIONS: &[&str] = &["run", "call", "check_call", "check_output", "Popen"];
const MOCKER_FIXTURES: &[&str] = &[
    "mocker",
    "class_mocker",
    "module_mocker",
    "package_mocker",
    "session_mocker",
];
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

enum Token<'t> {
    Literal(String),
    Expression(Node<'t>),
}

enum Command<'t> {
    Tokens {
        tokens: Vec<Token<'t>>,
        opaque: bool,
    },
    Interpolated {
        whole: Node<'t>,
        prefix: String,
    },
    Unknown,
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
        self.string_target_call(call, function, names.as_deref(), &args, chain);
        self.reader_call(call, function, names.as_deref(), &args, chain);
        self.subprocess_call(call, names.as_deref(), &args, chain);
        self.exec_call(call, names.as_deref(), &args, chain);
        self.module_scan_call(call, function, names.as_deref(), chain);
        self.path_loader_call(call, method.as_deref(), &args, chain);
        self.sys_path_call(call, function, &args, chain);
        self.sys_modules_call(call, function, &args);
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

    fn param_class(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> PythonSiteClass {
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
                let level = args.get(4, "level");
                if level.is_some_and(|level| text(level, self.analysis.source) != "0") {
                    self.push_site(
                        call,
                        PythonSiteKind::ComputedImport,
                        Some(PythonSiteClass::Unbounded),
                    );
                    return;
                }
                let from_list = self.from_list(args.get(3, "fromlist"), chain);
                self.dunder_import(call, args.get(0, "name"), &from_list, chain);
            }
            Some("importorskip") => self.module_or_site(call, args.get(0, "modname"), chain),
            Some("run_module") => match args.get(0, "mod_name") {
                Some(name) => match self.analysis.const_string(name, chain, 0) {
                    Some(module) => self.push_dynamic(&module, call),
                    None => {
                        let class = self.param_class(name, chain);
                        self.push_site(call, PythonSiteKind::ComputedPath, Some(class));
                    }
                },
                None => self.push_site(
                    call,
                    PythonSiteKind::ComputedPath,
                    Some(PythonSiteClass::Unbounded),
                ),
            },
            _ => {}
        }
    }

    fn from_list(&self, node: Option<Node<'t>>, chain: &[ScopeRef<'t>]) -> FromList {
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
                Some(name) if name != "*" => from_list.names.push(name),
                _ => from_list.computed = true,
            }
        }
        from_list
    }

    fn dunder_import(
        &mut self,
        call: Node<'t>,
        name: Option<Node<'t>>,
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
        let Some(module) = self.analysis.const_string(name, chain, 0) else {
            let class = self.analysis.module_name_class(name, chain);
            let keeps_bound = from_list.is_empty()
                || matches!(class, PythonSiteClass::Bounded(PythonBound::Prefix(_)));
            let class = if keeps_bound {
                class
            } else {
                PythonSiteClass::Unbounded
            };
            self.push_site(call, PythonSiteKind::ComputedImport, Some(class));
            return;
        };
        self.push_dynamic(&module, call);
        for submodule in &from_list.names {
            self.push_dynamic(&format!("{module}.{submodule}"), call);
        }
        if from_list.computed {
            let class = PythonSiteClass::Bounded(PythonBound::Prefix(format!("{module}.")));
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
        let is_relative = self
            .analysis
            .string_prefix(name, chain, 0)
            .is_some_and(|prefix| prefix.starts_with('.'));
        if !is_relative {
            return self.analysis.module_name_class(name, chain);
        }
        let Some(package) = package.filter(|package| package.kind() != "none") else {
            return self.param_class(name, chain);
        };
        let anchored_here = self.is_identifier(package, "__package__")
            || (self.is_identifier(package, "__name__") && self.analysis.is_init);
        if anchored_here {
            return PythonSiteClass::Bounded(PythonBound::Anchor("__package__".to_string()));
        }
        match self.analysis.const_string(package, chain, 0) {
            Some(anchor) => PythonSiteClass::Bounded(PythonBound::Anchor(anchor)),
            None => self.analysis.param_class(&[name, package], chain),
        }
    }

    fn is_identifier(&self, node: Node<'t>, name: &str) -> bool {
        node.kind() == "identifier" && text(node, self.analysis.source) == name
    }

    fn pytest_plugins(&mut self, statement: Node<'t>, value: Node<'t>, chain: &[ScopeRef<'t>]) {
        if let Some(module) = self.analysis.const_string(value, chain, 0) {
            self.push_dynamic(&module, statement);
            return;
        }
        let items = self
            .analysis
            .literal_items(value, chain, 0)
            .unwrap_or_else(|| vec![value]);
        for item in items {
            match self.analysis.const_string(item, chain, 0) {
                Some(module) => self.push_dynamic(&module, statement),
                None => {
                    let class = self.analysis.module_name_class(item, chain);
                    self.push_site(statement, PythonSiteKind::ComputedImport, Some(class));
                }
            }
        }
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

    fn record_path(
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

    fn path_argument(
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
            "open" => {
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
            Some("run_path") => (args.get(0, "path_name"), PythonPathKind::Runpy),
            _ => return,
        };
        self.path_argument(call, argument, kind, PythonSiteKind::ComputedPath, chain);
    }

    fn subprocess_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(names) = names else {
            return;
        };
        let is_subprocess = SUBPROCESS_FUNCTIONS
            .iter()
            .any(|function| ends_with(names, &["subprocess", function]))
            || ends_with(names, &["os", "system"]);
        if !is_subprocess {
            return;
        }
        let Some(command) = args.get(0, "args").or_else(|| args.get(0, "command")) else {
            if args.opaque {
                self.push_site(
                    call,
                    PythonSiteKind::SubprocessUnresolved,
                    Some(PythonSiteClass::Unbounded),
                );
            }
            return;
        };
        match self.command(command, chain, 0) {
            Command::Tokens { tokens, opaque } => {
                self.scan_python_command(call, &tokens, opaque, chain)
            }
            Command::Interpolated { whole, prefix } => {
                if prefix.split_whitespace().any(is_python_name) {
                    let class = self.param_class(whole, chain);
                    self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
                }
            }
            Command::Unknown => {
                let class = self.param_class(command, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
        }
    }

    fn command(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Command<'t> {
        if depth > 8 {
            return Command::Unknown;
        }
        let node = unwrap_parentheses(node);
        if let Some(literal) = self.analysis.const_string(node, chain, 0) {
            let tokens = literal
                .split_whitespace()
                .map(|word| Token::Literal(word.to_string()))
                .collect();
            return Command::Tokens {
                tokens,
                opaque: false,
            };
        }
        match node.kind() {
            "list" | "tuple" => {
                let tokens = named_children(node)
                    .into_iter()
                    .map(
                        |element| match self.analysis.const_string(element, chain, 0) {
                            Some(literal) => Token::Literal(literal),
                            None => Token::Expression(element),
                        },
                    )
                    .collect();
                Command::Tokens {
                    tokens,
                    opaque: false,
                }
            }
            "string" => match self.analysis.string_prefix(node, chain, 0) {
                Some(prefix) => Command::Interpolated {
                    whole: node,
                    prefix,
                },
                None => Command::Unknown,
            },
            "identifier" => match self.analysis.single_assignment(node, chain) {
                Some((found_at, value)) => self.command(value, &chain[..=found_at], depth + 1),
                None => Command::Unknown,
            },
            "binary_operator" if self.analysis.operator_is(node, "+") => {
                let (Some(left), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) else {
                    return Command::Unknown;
                };
                match (
                    self.command(left, chain, depth + 1),
                    self.command(right, chain, depth + 1),
                ) {
                    (
                        Command::Tokens { mut tokens, opaque },
                        Command::Tokens {
                            tokens: more,
                            opaque: more_opaque,
                        },
                    ) => {
                        tokens.extend(more);
                        Command::Tokens {
                            tokens,
                            opaque: opaque || more_opaque,
                        }
                    }
                    (Command::Tokens { tokens, .. }, _) => Command::Tokens {
                        tokens,
                        opaque: true,
                    },
                    _ => Command::Unknown,
                }
            }
            _ => Command::Unknown,
        }
    }

    fn is_interpreter(&self, token: &Token<'t>) -> bool {
        match token {
            Token::Literal(word) => is_python_name(word),
            Token::Expression(node) => self
                .analysis
                .dotted_names(*node)
                .is_some_and(|names| is_exactly(&names, &["sys", "executable"])),
        }
    }

    fn scan_python_command(
        &mut self,
        call: Node<'t>,
        tokens: &[Token<'t>],
        opaque: bool,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(interpreter) = tokens.iter().position(|token| self.is_interpreter(token)) else {
            if let Some(Token::Expression(program)) = tokens.first() {
                let class = self.param_class(*program, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
            return;
        };
        let mut index = interpreter + 1;
        while let Some(token) = tokens.get(index) {
            match token {
                Token::Literal(option) if option.starts_with('-') && option.len() > 1 => {
                    match option.as_str() {
                        "-m" => {
                            return self.python_module_option(call, tokens.get(index + 1), chain)
                        }
                        "-c" => {
                            return self.push_site(
                                call,
                                PythonSiteKind::SubprocessUnresolved,
                                Some(PythonSiteClass::Unbounded),
                            )
                        }
                        "-W" | "-X" => index += 2,
                        _ => index += 1,
                    }
                }
                Token::Literal(script) => {
                    return self.record_path(
                        call,
                        literal_path(script),
                        PythonPathKind::Subprocess,
                        PythonSiteKind::SubprocessUnresolved,
                        None,
                        chain,
                    )
                }
                Token::Expression(script) => {
                    return self.path_argument(
                        call,
                        Some(*script),
                        PythonPathKind::Subprocess,
                        PythonSiteKind::SubprocessUnresolved,
                        chain,
                    )
                }
            }
        }
        if opaque {
            self.push_site(
                call,
                PythonSiteKind::SubprocessUnresolved,
                Some(PythonSiteClass::Unbounded),
            );
        }
    }

    fn python_module_option(
        &mut self,
        call: Node<'t>,
        module: Option<&Token<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        match module {
            Some(Token::Literal(module)) => self.push_dynamic(module, call),
            Some(Token::Expression(node)) => {
                let class = self.param_class(*node, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
            None => {}
        }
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
            if let Some((reader, path)) = self.analysis.exec_source_path(argument) {
                if self.analysis.eval_path(path, chain, 0) == PathEval::Unknown {
                    self.suppressed.insert(reader.id());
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
        let mut has_unknown = false;
        for item in items {
            match item {
                PathItem::Expression(expression) => {
                    match self.analysis.eval_path(expression, chain, 0) {
                        PathEval::Repo(path) => {
                            self.push_path_ref(node, PythonPathKind::SysPathInsert, &path)
                        }
                        PathEval::External => {}
                        PathEval::Unknown => has_unknown = true,
                    }
                }
                PathItem::Opaque => has_unknown = true,
            }
        }
        if has_unknown {
            self.push_site(node, PythonSiteKind::SysPathEdit, None);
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

fn is_python_name(word: &str) -> bool {
    let name = word.rsplit('/').next().unwrap_or(word);
    name.strip_prefix("python")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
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
