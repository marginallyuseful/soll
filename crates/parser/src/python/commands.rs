use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, Binding, ScopeRef};
use super::extract::span_of;
use super::literals::is_module_name;
use super::loops::ContainerUse;
use super::paths::{literal_path, PathEval, PathValue};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::values::{python_escape, Escape};

const MAX_PLUS_EQUALS_STEPS: usize = 256;

const WORD_CONVERSIONS: &[&[&str]] =
    &[&["str"], &["os", "fspath"], &["pathlib", "Path"], &["Path"]];
use super::{
    Extractor, PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind, PythonTestLiteral,
};

enum CommandSource {
    Single,
    Positional { skip: usize },
    ArgvList { index: usize },
}

const PROCESS_CALLS: &[(&[&str], CommandSource)] = &[
    (&["subprocess", "run"], CommandSource::Single),
    (&["subprocess", "call"], CommandSource::Single),
    (&["subprocess", "check_call"], CommandSource::Single),
    (&["subprocess", "check_output"], CommandSource::Single),
    (&["subprocess", "Popen"], CommandSource::Single),
    (&["subprocess", "getoutput"], CommandSource::Single),
    (&["subprocess", "getstatusoutput"], CommandSource::Single),
    (&["os", "system"], CommandSource::Single),
    (&["os", "popen"], CommandSource::Single),
    (
        &["asyncio", "create_subprocess_shell"],
        CommandSource::Single,
    ),
    (
        &["asyncio", "create_subprocess_exec"],
        CommandSource::Positional { skip: 0 },
    ),
    (&["os", "execl"], CommandSource::Positional { skip: 1 }),
    (&["os", "execle"], CommandSource::Positional { skip: 1 }),
    (&["os", "execlp"], CommandSource::Positional { skip: 1 }),
    (&["os", "execlpe"], CommandSource::Positional { skip: 1 }),
    (&["os", "spawnl"], CommandSource::Positional { skip: 2 }),
    (&["os", "spawnle"], CommandSource::Positional { skip: 2 }),
    (&["os", "spawnlp"], CommandSource::Positional { skip: 2 }),
    (&["os", "spawnlpe"], CommandSource::Positional { skip: 2 }),
    (&["os", "execv"], CommandSource::ArgvList { index: 1 }),
    (&["os", "execve"], CommandSource::ArgvList { index: 1 }),
    (&["os", "execvp"], CommandSource::ArgvList { index: 1 }),
    (&["os", "execvpe"], CommandSource::ArgvList { index: 1 }),
    (&["os", "posix_spawn"], CommandSource::ArgvList { index: 1 }),
    (
        &["os", "posix_spawnp"],
        CommandSource::ArgvList { index: 1 },
    ),
    (&["os", "spawnv"], CommandSource::ArgvList { index: 2 }),
    (&["os", "spawnve"], CommandSource::ArgvList { index: 2 }),
    (&["os", "spawnvp"], CommandSource::ArgvList { index: 2 }),
    (&["os", "spawnvpe"], CommandSource::ArgvList { index: 2 }),
];

const WRAPPERS: &[&[&str]] = &[
    &["env"],
    &["uv", "run"],
    &["poetry", "run"],
    &["pipenv", "run"],
    &["pdm", "run"],
    &["hatch", "run"],
    &["conda", "run"],
];

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

const PROGRAMS_WITH_ANOTHER_MODULE_FLAG: &[&str] =
    &["git", "pytest", "py.test", "hg", "svn", "docker"];

#[derive(Clone)]
enum Directory<'t> {
    Inherited,
    Known(PathValue),
    External,
    Computed(Node<'t>),
}

#[derive(Clone)]
enum Token<'t> {
    Literal(String),
    Expression(Node<'t>),
    Word(Vec<Piece<'t>>),
    Separator(Operator),
}

enum CdTarget {
    Path(PathValue),
    External,
    Unknown,
}

const MAX_CD_WORDS: usize = 4;

const MAX_SHELL_DEPTH: usize = 8;

const COMMAND_KEYWORDS: &[&str] = &[
    "{", "if", "then", "else", "elif", "do", "while", "until", "!",
];

#[derive(Clone, Copy)]
struct Nesting {
    shell: bool,
    depth: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Operator {
    Sequence,
    Alternative,
    Concurrent,
    OpenSubshell,
    CloseSubshell,
}

enum Command<'t> {
    Tokens {
        tokens: Vec<Token<'t>>,
        opaque: bool,
        shell: bool,
    },
    Unknown,
}

#[derive(Clone)]
enum Piece<'t> {
    Text(String),
    Expression(Node<'t>),
}

enum OptionCluster {
    Module(Option<String>),
    Command,
    Skip(usize),
}

#[derive(Default)]
struct Word<'t> {
    text: String,
    pieces: Vec<Piece<'t>>,
    started: bool,
}

impl<'t> Word<'t> {
    fn push_expression(&mut self, node: Node<'t>) {
        self.pieces.push(Piece::Expression(node));
        self.started = true;
    }

    fn push_character(&mut self, character: char) {
        self.text.push(character);
        match self.pieces.last_mut() {
            Some(Piece::Text(text)) => text.push(character),
            _ => self.pieces.push(Piece::Text(character.to_string())),
        }
        self.started = true;
    }

    fn has_expressions(&self) -> bool {
        self.pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Expression(_)))
    }

    fn finish(&mut self) -> Vec<Token<'t>> {
        let mut word = std::mem::take(self);
        if !word.started {
            return Vec::new();
        }
        if !word.has_expressions() {
            return vec![Token::Literal(word.text)];
        }
        let mut tokens = Vec::new();
        if let Some(Piece::Text(prefix)) = word.pieces.first() {
            if is_redirection_operator(prefix) {
                tokens.push(Token::Literal(prefix.clone()));
                word.pieces.remove(0);
            }
        }
        tokens.push(match word.pieces.as_slice() {
            [Piece::Expression(single)] => Token::Expression(*single),
            [Piece::Text(prefix), ..] if is_python_name(prefix) => Token::Literal(prefix.clone()),
            _ => Token::Word(word.pieces),
        });
        tokens
    }
}

fn is_redirection_operator(text: &str) -> bool {
    let operator = text.trim_start_matches(|character: char| character.is_ascii_digit());
    operator.contains(['<', '>'])
        && operator
            .chars()
            .all(|character| matches!(character, '<' | '>' | '&'))
}

impl<'t> Extractor<'_, 't> {
    pub(super) fn subprocess_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(source) = names.and_then(command_source) else {
            return;
        };
        let cwd = &self.directory_of(args.keyword("cwd"), chain);
        match source {
            CommandSource::Single => {
                let command = args
                    .get(0, "args")
                    .or_else(|| args.get(0, "command"))
                    .or_else(|| args.get(0, "cmd"));
                self.scan_command_node(call, command, args.opaque, cwd, chain, 0);
                if let Some((script, scope)) =
                    command.and_then(|command| self.shell_list_script(command, args, chain))
                {
                    self.scan_command_node(call, Some(script), false, cwd, &chain[..scope], 0);
                }
            }
            CommandSource::ArgvList { index } => {
                let argv = args
                    .get(*index, "args")
                    .or_else(|| args.get(*index, "argv"));
                self.scan_command_node(call, argv, args.opaque, cwd, chain, 0);
            }
            CommandSource::Positional { skip } => {
                let tokens: Vec<Token<'t>> = (*skip..args.positional_count())
                    .filter_map(|index| args.get(index, ""))
                    .map(|node| self.token_of(node, chain))
                    .collect();
                let nesting = Nesting {
                    shell: false,
                    depth: 0,
                };
                self.scan_command(call, &tokens, args.opaque, nesting, cwd, chain);
            }
        }
    }

    fn scan_command_node(
        &mut self,
        call: Node<'t>,
        node: Option<Node<'t>>,
        opaque: bool,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) {
        let Some(node) = node else {
            if opaque {
                self.unbounded_subprocess_site(call);
            }
            return;
        };
        self.mutation_sites(call, node, chain);
        let is_shell = match self.command(node, chain, 0) {
            Command::Tokens {
                tokens,
                opaque,
                shell,
            } => {
                let nesting = Nesting { shell, depth };
                self.scan_command(call, &tokens, opaque, nesting, cwd, chain);
                shell
            }
            Command::Unknown => {
                let class = self.param_class(node, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
                true
            }
        };
        if is_shell {
            self.computed_part_records(call, node, chain);
        }
    }

    fn has_site_of_class(&self, call: Node<'t>, class: &PythonSiteClass) -> bool {
        let start = span_of(call).start;
        self.sites.iter().any(|site| {
            site.start == start
                && site.class.as_ref() == Some(class)
                && matches!(
                    site.kind,
                    PythonSiteKind::SubprocessUnresolved | PythonSiteKind::ComputedMainModule
                )
        })
    }

    fn shell_list_script(
        &self,
        command: Node<'t>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(Node<'t>, usize)> {
        let shell = args.keyword("shell")?;
        let is_false = ["False", "None", "0"].contains(&text(shell, self.analysis.source));
        let command = unwrap_parentheses(command);
        let (command, scope) = match command.kind() {
            "identifier" => self
                .analysis
                .single_assignment(command, chain)
                .map(|(found_at, value)| (unwrap_parentheses(value), found_at + 1))?,
            _ => (command, chain.len()),
        };
        if is_false || !matches!(command.kind(), "list" | "tuple") {
            return None;
        }
        let script = named_children(command).into_iter().next()?;
        Some((script, scope))
    }

    fn computed_part_records(&mut self, call: Node<'t>, node: Node<'t>, chain: &[ScopeRef<'t>]) {
        for (part, scope, bounded) in self.computed_parts(node, chain.len(), chain, 0) {
            let chain = &chain[..scope];
            let mut paths: Vec<PathValue> =
                self.string_word_path(part, chain).into_iter().collect();
            match self.analysis.eval_path(part, chain, 0) {
                PathEval::Repo(path) => paths.push(path),
                PathEval::External => {}
                PathEval::Unknown if paths.is_empty() => {
                    let is_computed = self.analysis.const_string(part, chain, 0).is_none();
                    let class = match bounded {
                        true => self.param_class(part, chain),
                        false => PythonSiteClass::Unbounded,
                    };
                    if is_computed && !self.has_site_of_class(call, &class) {
                        self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
                    }
                }
                PathEval::Unknown => {}
            }
            for path in paths {
                if !self.has_path_ref(call, &path) {
                    self.push_path_ref(call, PythonPathKind::Subprocess, &path);
                }
            }
        }
    }

    fn computed_parts(
        &self,
        node: Node<'t>,
        scope: usize,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Vec<(Node<'t>, usize, bool)> {
        let node = unwrap_parentheses(node);
        let chain = &chain[..scope];
        if depth > 8 || self.analysis.const_string(node, chain, 0).is_some() {
            return Vec::new();
        }
        let operands = |fields: &[&str]| -> Vec<Node<'t>> {
            fields
                .iter()
                .filter_map(|field| node.child_by_field_name(field))
                .collect()
        };
        let nested = |nodes: Vec<Node<'t>>| -> Vec<(Node<'t>, usize, bool)> {
            nodes
                .into_iter()
                .flat_map(|inner| self.computed_parts(inner, scope, chain, depth + 1))
                .collect()
        };
        match node.kind() {
            "string" => {
                let pieces = merged_pieces(self.interpolation_pieces(node));
                (0..pieces.len())
                    .filter_map(|index| match pieces[index] {
                        Piece::Expression(expression) => {
                            Some((expression, scope, is_bounded_part(&pieces, index)))
                        }
                        Piece::Text(_) => None,
                    })
                    .collect()
            }
            "identifier" => match self.analysis.single_assignment(node, chain) {
                Some((found_at, value)) => {
                    self.computed_parts(value, found_at + 1, chain, depth + 1)
                }
                None => vec![(node, scope, true)],
            },
            "binary_operator" if self.analysis.operator_is(node, "+") => {
                let pieces = merged_pieces(self.concatenation_pieces(node, chain));
                nested(operands(&["left", "right"]))
                    .into_iter()
                    .map(|(part, scope, bounded)| {
                        let index = pieces.iter().position(
                            |piece| matches!(piece, Piece::Expression(found) if *found == part),
                        );
                        let bounded = match index {
                            Some(index) => bounded && is_bounded_part(&pieces, index),
                            None => bounded,
                        };
                        (part, scope, bounded)
                    })
                    .collect()
            }
            "binary_operator" if self.analysis.operator_is(node, "%") => {
                let mut parts = nested(operands(&["left"]));
                for right in operands(&["right"]) {
                    let right = unwrap_parentheses(right);
                    match right.kind() {
                        "tuple" => parts.extend(nested(named_children(right))),
                        _ => parts.extend(nested(vec![right])),
                    }
                }
                parts
            }
            "call" => match self.formatting_call(node) {
                Some((object, arguments)) => {
                    let mut parts = nested(vec![object]);
                    parts.extend(nested(arguments));
                    parts
                }
                None => vec![(node, scope, true)],
            },
            "list" | "tuple" => nested(named_children(node)),
            _ => vec![(node, scope, true)],
        }
    }

    fn concatenation_pieces(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> Vec<Piece<'t>> {
        let node = unwrap_parentheses(node);
        if let Some(literal) = self.analysis.const_string(node, chain, 0) {
            return vec![Piece::Text(literal)];
        }
        match node.kind() {
            "binary_operator" if self.analysis.operator_is(node, "+") => ["left", "right"]
                .iter()
                .filter_map(|field| node.child_by_field_name(field))
                .flat_map(|operand| self.concatenation_pieces(operand, chain))
                .collect(),
            "string" => self.interpolation_pieces(node),
            _ => vec![Piece::Expression(node)],
        }
    }

    fn formatting_call(&self, call: Node<'t>) -> Option<(Node<'t>, Vec<Node<'t>>)> {
        let function = call.child_by_field_name("function")?;
        let attribute = function.child_by_field_name("attribute")?;
        let object = function.child_by_field_name("object")?;
        if !["format", "join"].contains(&text(attribute, self.analysis.source)) {
            return None;
        }
        let arguments = named_children(call.child_by_field_name("arguments")?)
            .into_iter()
            .map(|argument| match argument.kind() {
                "keyword_argument" => argument.child_by_field_name("value").unwrap_or(argument),
                _ => argument,
            })
            .collect();
        Some((object, arguments))
    }

    fn directory_of(&self, cwd: Option<Node<'t>>, chain: &[ScopeRef<'t>]) -> Directory<'t> {
        let Some(cwd) = cwd else {
            return Directory::Inherited;
        };
        match self.analysis.eval_path(cwd, chain, 0) {
            PathEval::Repo(directory) => Directory::Known(directory),
            PathEval::External => Directory::External,
            PathEval::Unknown => Directory::Computed(cwd),
        }
    }

    fn mutation_sites(&mut self, call: Node<'t>, command: Node<'t>, chain: &[ScopeRef<'t>]) {
        for list in self.command_lists(command) {
            let name = text(list, self.analysis.source);
            let Some((depth, _)) = self.analysis.lookup(name, chain) else {
                continue;
            };
            let uses = self.analysis.container_uses(chain[depth].node, name);
            let mut values: Vec<Node<'t>> = uses
                .iter()
                .filter_map(|usage| match usage {
                    ContainerUse::Mutated(value) => Some(*value),
                    _ => None,
                })
                .collect();
            if matches!(self.extended_list(list, chain, 0), Command::Unknown) {
                let extensions = extended_values(&uses);
                if extensions.len() > MAX_PLUS_EQUALS_STEPS {
                    let class = Some(PythonSiteClass::Unbounded);
                    self.push_site(call, PythonSiteKind::SubprocessUnresolved, class);
                    continue;
                }
                values.extend(extensions);
            }
            for value in values {
                let class = self.param_class(value, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
        }
    }

    fn command_lists(&self, command: Node<'t>) -> Vec<Node<'t>> {
        let command = unwrap_parentheses(command);
        match command.kind() {
            "identifier" => vec![command],
            "binary_operator" if self.analysis.operator_is(command, "+") => ["left", "right"]
                .into_iter()
                .filter_map(|field| command.child_by_field_name(field))
                .flat_map(|operand| self.command_lists(operand))
                .collect(),
            "list" | "tuple" => named_children(command)
                .into_iter()
                .filter(|element| element.kind() == "list_splat")
                .filter_map(|splat| named_children(splat).into_iter().next())
                .flat_map(|splatted| self.command_lists(splatted))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn unbounded_subprocess_site(&mut self, call: Node<'t>) {
        self.push_site(
            call,
            PythonSiteKind::SubprocessUnresolved,
            Some(PythonSiteClass::Unbounded),
        );
    }

    fn token_of(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> Token<'t> {
        let literal = self
            .analysis
            .const_string(node, chain, 0)
            .or_else(|| self.which_lookup(node, chain));
        match literal {
            Some(literal) => Token::Literal(literal),
            None => Token::Expression(node),
        }
    }

    /// Gives the literal argument of `shutil.which("node")`.
    /// The lookup returns the path of that command on PATH, or None, so the command name stands for it.
    fn which_lookup(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<String> {
        let node = unwrap_parentheses(node);
        if node.kind() != "call" {
            return None;
        }
        let names = self
            .analysis
            .dotted_names(node.child_by_field_name("function")?)?;
        if !is_exactly(&names, &["shutil", "which"]) {
            return None;
        }
        let args = Args::of(node, self.analysis.source);
        if args.opaque || args.positional_count() != 1 {
            return None;
        }
        self.analysis.const_string(args.get(0, "cmd")?, chain, 0)
    }

    fn command(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Command<'t> {
        if depth > 8 {
            return Command::Unknown;
        }
        let node = unwrap_parentheses(node);
        if let Some(literal) = self.analysis.const_string(node, chain, 0) {
            return Command::Tokens {
                tokens: shell_tokens(vec![Piece::Text(literal)]),
                opaque: false,
                shell: true,
            };
        }
        match node.kind() {
            "list" | "tuple" => self.list_command(node, chain, depth),
            "string" => Command::Tokens {
                tokens: shell_tokens(self.interpolation_pieces(node)),
                opaque: false,
                shell: true,
            },
            "identifier" => match self.analysis.single_assignment(node, chain) {
                Some((_, value)) if is_container(value) && !self.is_stable_list(node, chain) => {
                    Command::Unknown
                }
                Some((found_at, value)) => self.command(value, &chain[..=found_at], depth + 1),
                None => self.extended_list(node, chain, depth),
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
                        Command::Tokens {
                            mut tokens,
                            opaque,
                            shell,
                        },
                        Command::Tokens {
                            tokens: more,
                            opaque: more_opaque,
                            shell: more_shell,
                        },
                    ) => {
                        tokens.extend(more);
                        Command::Tokens {
                            tokens,
                            opaque: opaque || more_opaque,
                            shell: shell || more_shell,
                        }
                    }
                    (
                        Command::Tokens {
                            mut tokens, shell, ..
                        },
                        _,
                    ) => {
                        tokens.push(Token::Expression(unwrap_parentheses(right)));
                        Command::Tokens {
                            tokens,
                            opaque: true,
                            shell,
                        }
                    }
                    _ => Command::Unknown,
                }
            }
            _ => Command::Unknown,
        }
    }

    fn list_command(&self, list: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Command<'t> {
        let mut tokens = Vec::new();
        let mut opaque = false;
        for element in named_children(list) {
            match self.splatted_words(element, chain, depth) {
                Some((words, words_opaque)) => {
                    tokens.extend(words);
                    opaque |= words_opaque;
                }
                None => tokens.push(self.token_of(element, chain)),
            }
        }
        Command::Tokens {
            tokens,
            opaque,
            shell: false,
        }
    }

    fn splatted_words(
        &self,
        element: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<(Vec<Token<'t>>, bool)> {
        if element.kind() != "list_splat" {
            return None;
        }
        let splatted = named_children(element).into_iter().next()?;
        self.word_list(splatted, chain, depth + 1)
    }

    fn word_list(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<(Vec<Token<'t>>, bool)> {
        match self.command(node, chain, depth) {
            Command::Tokens {
                tokens,
                opaque,
                shell: false,
            } => Some((tokens, opaque)),
            _ => None,
        }
    }

    /// Reads a local list that one assignment creates and `+=` statements in the same block extend.
    /// Each word of the list at the call is a word of one of these values, in source order.
    fn extended_list(&self, name: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Command<'t> {
        let Some((scope, first, extensions)) = self.list_extensions(name, chain) else {
            return Command::Unknown;
        };
        let chain = &chain[..=scope];
        let mut words = Vec::new();
        let mut opaque = false;
        for part in std::iter::once(first).chain(extensions) {
            let Some((tokens, part_opaque)) = self.word_list(part, chain, depth + 1) else {
                return Command::Unknown;
            };
            words.extend(tokens);
            opaque |= part_opaque;
        }
        Command::Tokens {
            tokens: words,
            opaque,
            shell: false,
        }
    }

    fn list_extensions(
        &self,
        name: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(usize, Node<'t>, Vec<Node<'t>>)> {
        let source = self.analysis.source;
        let name = text(name, source);
        if self.analysis.is_reassigned(name) {
            return None;
        }
        let (scope, bindings) = self.analysis.lookup(name, chain)?;
        let assigned: Vec<Node<'t>> = bindings
            .iter()
            .filter_map(|binding| match binding {
                Binding::Assign(value) => Some(*value),
                _ => None,
            })
            .collect();
        let [first] = assigned.as_slice() else {
            return None;
        };
        let uses = self.analysis.container_uses(chain[scope].node, name);
        if !self.uses_keep_the_value(&uses) {
            return None;
        }
        let extensions = extended_values(&uses);
        if extensions.len() > MAX_PLUS_EQUALS_STEPS {
            return None;
        }
        let others = bindings
            .iter()
            .filter(|binding| matches!(binding, Binding::Other))
            .count();
        let fits = !extensions.is_empty()
            && others == extensions.len()
            && bindings.len() == others + 1
            && extensions.iter().all(|extension| {
                first.end_byte() <= extension.start_byte()
                    && self.is_plus_equals(*extension)
                    && enclosing_block(*extension) == enclosing_block(*first)
            });
        fits.then_some((scope, *first, extensions))
    }

    /// Tells if a list name keeps the value of its one assignment up to each read.
    /// A name that is only a loop target or a parameter has no container to check.
    fn is_stable_list(&self, name: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let name = text(name, self.analysis.source);
        let Some((scope, bindings)) = self.analysis.lookup(name, chain) else {
            return true;
        };
        if !matches!(bindings, [Binding::Assign(_)]) {
            return true;
        }
        let uses = self.analysis.container_uses(chain[scope].node, name);
        self.uses_keep_the_value(&uses)
    }

    fn uses_keep_the_value(&self, uses: &[ContainerUse<'t>]) -> bool {
        uses.iter().all(|usage| match usage {
            ContainerUse::Assigned
            | ContainerUse::Extended(_)
            | ContainerUse::Mutated(_)
            | ContainerUse::Copied => true,
            ContainerUse::Read(identifier) => self.is_command_argument(*identifier),
            ContainerUse::Viewed(_) => false,
        })
    }

    fn is_command_argument(&self, identifier: Node<'t>) -> bool {
        let mut current = identifier;
        while let Some(parent) = current.parent() {
            match parent.kind() {
                "parenthesized_expression" | "keyword_argument" => current = parent,
                "argument_list" => {
                    let Some(call) = parent.parent() else {
                        return false;
                    };
                    let is_process_call = call
                        .child_by_field_name("function")
                        .and_then(|function| self.analysis.dotted_names(function))
                        .is_some_and(|names| command_source(&names).is_some());
                    return is_process_call && self.hides_the_argv_list(call);
                }
                _ => return false,
            }
        }
        false
    }

    /// Tells if the result of a process call cannot give the argv list back.
    /// `Popen(cmd).args` and `run(cmd).args` are the same list object as `cmd`.
    fn hides_the_argv_list(&self, call: Node<'t>) -> bool {
        let Some(parent) = call.parent() else {
            return true;
        };
        match parent.kind() {
            "expression_statement" => true,
            "attribute" => !self.exposes_the_argv_list(parent),
            "assignment" if parent.child_by_field_name("right") == Some(call) => parent
                .child_by_field_name("left")
                .filter(|target| target.kind() == "identifier")
                .is_some_and(|target| self.name_reads_only_other_attributes(target)),
            "as_pattern" => named_children(parent)
                .into_iter()
                .find(|child| child.kind() == "as_pattern_target")
                .and_then(|target| named_children(target).into_iter().next())
                .filter(|target| target.kind() == "identifier")
                .is_some_and(|target| self.name_reads_only_other_attributes(target)),
            _ => false,
        }
    }

    fn exposes_the_argv_list(&self, attribute: Node<'t>) -> bool {
        attribute
            .child_by_field_name("attribute")
            .is_some_and(|name| matches!(text(name, self.analysis.source), "args" | "__dict__"))
    }

    fn name_reads_only_other_attributes(&self, target: Node<'t>) -> bool {
        let name = text(target, self.analysis.source);
        let mut scope = target;
        while let Some(parent) = scope.parent() {
            scope = parent;
            if matches!(scope.kind(), "function_definition" | "lambda" | "module") {
                break;
            }
        }
        let mut pending = vec![scope];
        while let Some(node) = pending.pop() {
            pending.extend(named_children(node));
            if node.kind() != "identifier"
                || node == target
                || text(node, self.analysis.source) != name
            {
                continue;
            }
            let reads_another_attribute = node.parent().is_some_and(|parent| {
                parent.kind() == "attribute"
                    && parent.child_by_field_name("object") == Some(node)
                    && !self.exposes_the_argv_list(parent)
            });
            if !reads_another_attribute {
                return false;
            }
        }
        true
    }

    fn is_plus_equals(&self, extension: Node<'t>) -> bool {
        extension
            .parent()
            .and_then(|statement| statement.child_by_field_name("operator"))
            .is_some_and(|operator| text(operator, self.analysis.source) == "+=")
    }

    fn interpolation_pieces(&self, node: Node<'t>) -> Vec<Piece<'t>> {
        let is_raw = named_children(node)
            .into_iter()
            .find(|part| part.kind() == "string_start")
            .is_some_and(|start| text(start, self.analysis.source).contains(['r', 'R']));
        named_children(node)
            .into_iter()
            .flat_map(|part| match part.kind() {
                "string_content" => decoded(text(part, self.analysis.source), is_raw, part),
                "escape_interpolation" => vec![Piece::Text(
                    text(part, self.analysis.source).chars().take(1).collect(),
                )],
                "interpolation" => part
                    .child_by_field_name("expression")
                    .map(Piece::Expression)
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn is_interpreter(&self, token: &Token<'t>, chain: &[ScopeRef<'t>]) -> bool {
        match token {
            Token::Literal(word) => is_python_name(word),
            Token::Expression(node) => self
                .analysis
                .dotted_names(*node)
                .is_some_and(|names| is_exactly(&names, &["sys", "executable"])),
            Token::Word(pieces) => match self.word_path(pieces, chain) {
                PathEval::Repo(path) => is_python_name(&path.relative_path()),
                _ => false,
            },
            Token::Separator(_) => false,
        }
    }

    fn scan_command(
        &mut self,
        call: Node<'t>,
        tokens: &[Token<'t>],
        opaque: bool,
        nesting: Nesting,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        if opaque && tokens.is_empty() {
            self.unbounded_subprocess_site(call);
            return;
        }
        if !nesting.shell {
            return self.scan_segment(call, tokens, opaque, nesting, cwd, chain);
        }
        let segments = segments(tokens);
        let last = segments
            .iter()
            .rposition(|(segment, _)| !segment.is_empty())
            .unwrap_or_default();
        let mut targets: Vec<CdTarget> = Vec::new();
        for (index, (segment, _)) in segments.into_iter().enumerate() {
            let is_opaque = opaque && index == last;
            let keywords = leading_keywords(segment);
            let (command, redirection_targets) = without_redirections(&segment[keywords..]);
            for directory in self.directories(call, cwd, &targets) {
                self.data_arguments(call, &redirection_targets, &directory, chain);
            }
            let taken: Vec<Token<'t>> = segment[..keywords]
                .iter()
                .cloned()
                .chain(redirection_targets)
                .collect();
            if !taken.is_empty() {
                for directory in self.directories(call, cwd, &targets) {
                    self.record_program_words(call, &taken, &directory);
                }
                self.file_anchored_arguments(call, &taken, chain);
            }
            if keywords > 0 {
                self.record_keyword_command_words(call, &command);
            }
            if let Some(arguments) = cd_arguments(&command) {
                self.record_cd_words(call, &command);
                targets.push(self.cd_target(call, arguments, chain));
            } else if !command.is_empty() {
                for directory in self.directories(call, cwd, &targets) {
                    self.scan_segment(call, &command, is_opaque, nesting, &directory, chain);
                }
            }
        }
    }

    fn directories(
        &mut self,
        call: Node<'t>,
        cwd: &Directory<'t>,
        targets: &[CdTarget],
    ) -> Vec<Directory<'t>> {
        let mut directories = vec![cwd.clone()];
        let combinations: Vec<Vec<&CdTarget>> = if targets.len() > MAX_CD_WORDS {
            self.unbounded_subprocess_site(call);
            vec![targets.iter().collect()]
        } else {
            (1..(1usize << targets.len()))
                .map(|combination| in_combination(targets, combination))
                .collect()
        };
        for combination in combinations {
            let moved = combination
                .into_iter()
                .try_fold(cwd.clone(), |base, target| moved_to(&base, target));
            if let Some(moved) = moved {
                if !directories.iter().any(|known| is_same(known, &moved)) {
                    directories.push(moved);
                }
            }
        }
        directories
    }

    fn cd_target(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        chain: &[ScopeRef<'t>],
    ) -> CdTarget {
        let target = arguments
            .iter()
            .find(|token| !matches!(token, Token::Literal(word) if word.starts_with('-')));
        match target {
            Some(Token::Literal(target)) if has_shell_expansion(target) => {
                self.unbounded_subprocess_site(call);
                CdTarget::Unknown
            }
            Some(Token::Literal(target)) => match literal_path(target) {
                PathEval::Repo(target) => CdTarget::Path(target),
                _ => CdTarget::External,
            },
            Some(Token::Expression(target)) => {
                let class = self.param_class(*target, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
                CdTarget::Unknown
            }
            Some(Token::Word(pieces)) => match self.word_path(pieces, chain) {
                PathEval::Repo(target) => CdTarget::Path(target),
                PathEval::External => CdTarget::External,
                PathEval::Unknown => {
                    self.word_site(call, pieces, chain);
                    CdTarget::Unknown
                }
            },
            _ => CdTarget::External,
        }
    }

    fn scan_segment(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        opaque: bool,
        nesting: Nesting,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        if self.scan_shell_command(call, segment, nesting.depth, cwd, chain) {
            return;
        }
        let shell = nesting.shell;
        let positions = program_positions(segment);
        let program_interpreter = positions
            .possible
            .into_iter()
            .find(|index| self.is_interpreter(&segment[*index], chain));
        match program_interpreter {
            Some(interpreter) => {
                self.record_program_words(call, &segment[..interpreter], cwd);
                if let Token::Word(pieces) = &segment[interpreter] {
                    self.word_script(call, pieces, cwd, chain);
                }
                let arguments = &segment[interpreter + 1..];
                self.interpreter_arguments(call, arguments, opaque, shell, cwd, chain);
                self.file_anchored_arguments(call, &segment[interpreter + 1..], chain);
            }
            None => {
                self.scan_other_program(call, segment, cwd, chain);
                if let Some(interpreter) = self.launched_interpreter(segment, chain) {
                    let arguments = &segment[interpreter + 1..];
                    self.interpreter_arguments(call, arguments, opaque, shell, cwd, chain);
                }
            }
        }
    }

    fn launched_interpreter(&self, segment: &[Token<'t>], chain: &[ScopeRef<'t>]) -> Option<usize> {
        (1..segment.len()).find(|index| self.is_interpreter(&segment[*index], chain))
    }

    fn interpreter_arguments(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        opaque: bool,
        shell: bool,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        self.interpreter_script(call, arguments, shell, cwd, chain);
        if opaque {
            self.unbounded_subprocess_site(call);
        }
    }

    fn interpreter_script(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        shell: bool,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let mut index = 0;
        while let Some(token) = arguments.get(index) {
            match token {
                Token::Literal(option) if option.starts_with('-') && option.len() > 1 => {
                    match option_cluster(option) {
                        OptionCluster::Module(Some(module)) => {
                            return self.literal_main_module(call, &module, cwd, chain)
                        }
                        OptionCluster::Module(None) => {
                            return self.python_module_option(
                                call,
                                arguments.get(index + 1),
                                cwd,
                                chain,
                            )
                        }
                        OptionCluster::Command => return self.unbounded_subprocess_site(call),
                        OptionCluster::Skip(count) => index += count,
                    }
                }
                Token::Literal(script) if shell && has_command_substitution(script) => {
                    return self.unbounded_subprocess_site(call)
                }
                Token::Literal(script) => {
                    return self.record_command_path(call, literal_path(script), None, cwd, chain)
                }
                Token::Expression(script) => {
                    return self.command_path_argument(call, *script, cwd, chain)
                }
                Token::Word(pieces) => return self.word_script(call, pieces, cwd, chain),
                Token::Separator(_) => break,
            }
        }
    }

    fn scan_shell_command(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        depth: usize,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) -> bool {
        let is_shell = matches!(segment.first(), Some(Token::Literal(program)) if SHELLS.contains(&basename(program)));
        if !is_shell {
            return false;
        }
        let command_flag = segment
            .iter()
            .position(|token| matches!(token, Token::Literal(option) if is_command_flag(option)));
        match command_flag {
            None => self.scan_shell_script(call, &segment[1..], cwd, chain),
            Some(_) if depth >= MAX_SHELL_DEPTH => self.unbounded_subprocess_site(call),
            Some(flag) => {
                let nested = Nesting {
                    shell: true,
                    depth: depth + 1,
                };
                match segment.get(flag + 1) {
                    Some(Token::Literal(script)) => {
                        let tokens = shell_tokens(vec![Piece::Text(script.clone())]);
                        self.scan_command(call, &tokens, false, nested, cwd, chain);
                    }
                    Some(Token::Word(pieces)) => {
                        let tokens = shell_tokens(pieces.clone());
                        self.scan_command(call, &tokens, false, nested, cwd, chain);
                    }
                    Some(Token::Expression(node)) => {
                        self.scan_command_node(call, Some(*node), false, cwd, chain, depth + 1)
                    }
                    _ => {}
                }
            }
        }
        true
    }

    fn scan_shell_script(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        match shell_script(arguments) {
            Some(Token::Literal(path)) => {
                self.record_command_path(call, literal_path(path), None, cwd, chain)
            }
            Some(Token::Expression(node)) => self.command_path_argument(call, *node, cwd, chain),
            Some(Token::Word(pieces)) => self.word_script(call, pieces, cwd, chain),
            _ => {}
        }
    }

    fn scan_other_program(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        match segment.first() {
            Some(Token::Expression(program)) => match self.analysis.eval_path(*program, chain, 0) {
                evaluated @ PathEval::Repo(_) => {
                    self.record_command_path(call, evaluated, Some(*program), cwd, chain)
                }
                PathEval::External => {}
                PathEval::Unknown => {
                    let class = self.program_class(*program, chain);
                    self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
                }
            },
            Some(Token::Word(pieces)) => self.word_script(call, pieces, cwd, chain),
            Some(Token::Literal(_)) => {
                self.record_program_words(call, segment, cwd);
                self.record_module_flags(call, segment);
                if cd_arguments(segment).is_none() {
                    let end = self
                        .launched_interpreter(segment, chain)
                        .unwrap_or(segment.len());
                    self.data_arguments(call, &segment[1..end], cwd, chain);
                }
            }
            _ => {}
        }
        self.file_anchored_arguments(call, segment.get(1..).unwrap_or_default(), chain);
    }

    fn data_arguments(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let follows_a_module_flag = |index: usize| {
            index.checked_sub(1).is_some_and(
                |before| matches!(&arguments[before], Token::Literal(flag) if flag == "-m"),
            )
        };
        for (index, argument) in arguments.iter().enumerate() {
            if follows_a_module_flag(index) {
                continue;
            }
            match argument {
                Token::Literal(word) => {
                    let value = match word.strip_prefix('-') {
                        Some(option) => match option.split_once('=') {
                            Some((_, value)) => value,
                            None => continue,
                        },
                        None => word.as_str(),
                    };
                    if let Some(path) = data_path(value, cwd) {
                        self.push_path_ref(call, PythonPathKind::FileRead, &path);
                    }
                }
                Token::Expression(node) => match self.analysis.eval_path(*node, chain, 0) {
                    PathEval::Unknown => {
                        let class = self.param_class(*node, chain);
                        self.push_site(call, PythonSiteKind::ReaderUnresolved, Some(class));
                    }
                    PathEval::Repo(path) => {
                        if let Some(path) = cwd_data_path(path, cwd) {
                            if !self.has_path_ref(call, &path) {
                                self.push_path_ref(call, PythonPathKind::FileRead, &path);
                            }
                        }
                    }
                    PathEval::External => {}
                },
                Token::Word(_) | Token::Separator(_) => {}
            }
        }
    }

    fn file_anchored_arguments(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        chain: &[ScopeRef<'t>],
    ) {
        for argument in arguments {
            let paths = match argument {
                Token::Expression(node) => {
                    let mut paths: Vec<PathValue> =
                        self.string_word_path(*node, chain).into_iter().collect();
                    if let PathEval::Repo(path) = self.analysis.eval_path(*node, chain, 0) {
                        paths.push(path);
                    }
                    paths
                }
                Token::Word(pieces) => match self.word_path(&argument_value(pieces), chain) {
                    PathEval::Repo(path) => vec![path],
                    PathEval::External => Vec::new(),
                    PathEval::Unknown => {
                        self.word_site(call, pieces, chain);
                        Vec::new()
                    }
                },
                _ => continue,
            };
            for path in paths {
                let is_file_anchored = matches!(
                    path.anchor,
                    PythonPathAnchor::FileDir | PythonPathAnchor::ModuleFile(_)
                );
                if is_file_anchored && !self.has_path_ref(call, &path) {
                    self.push_path_ref(call, PythonPathKind::Subprocess, &path);
                }
            }
        }
    }

    fn string_word_path(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<PathValue> {
        if node.kind() != "string" {
            return None;
        }
        let pieces = self.interpolation_pieces(node);
        match self.word_path(&argument_value(&pieces), chain) {
            PathEval::Repo(path) => Some(path),
            _ => None,
        }
    }

    fn word_path(&self, pieces: &[Piece<'t>], chain: &[ScopeRef<'t>]) -> PathEval {
        let piece_text = |piece: &Piece<'t>| match piece {
            Piece::Text(text) => Some(text.clone()),
            Piece::Expression(node) => self.analysis.const_string(*node, chain, 0),
        };
        let pieces: Vec<&Piece<'t>> = pieces
            .iter()
            .filter(|piece| !matches!(piece, Piece::Text(text) if text.is_empty()))
            .collect();
        if let Some(literal) = pieces
            .iter()
            .map(|piece| piece_text(piece))
            .collect::<Option<String>>()
        {
            return literal_path(&literal);
        }
        let [Piece::Expression(base), rest @ ..] = pieces.as_slice() else {
            return PathEval::Unknown;
        };
        let Some(suffix) = rest
            .iter()
            .map(|piece| piece_text(piece))
            .collect::<Option<String>>()
        else {
            return PathEval::Unknown;
        };
        match self.analysis.eval_path(*base, chain, 0) {
            PathEval::Repo(base) => base
                .with_suffix(&suffix)
                .map_or(PathEval::Unknown, PathEval::Repo),
            evaluated => evaluated,
        }
    }

    fn word_script(
        &mut self,
        call: Node<'t>,
        pieces: &[Piece<'t>],
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        match self.word_path(pieces, chain) {
            PathEval::Unknown => self.word_site(call, pieces, chain),
            evaluated => self.record_command_path(call, evaluated, None, cwd, chain),
        }
    }

    /// Gives the class of a program expression with the rule of the program words.
    /// A parameter gives Param as the whole word or as the base of a join with a relative literal.
    /// The caller then names the directory, so `str(tools / "etcd")` is Param and `tools.upper()` is Unbounded.
    fn program_class(&self, program: Node<'t>, chain: &[ScopeRef<'t>]) -> PythonSiteClass {
        match self.param_class(program, chain) {
            PythonSiteClass::Param { prefix: None, .. }
                if !self.is_whole_value(program)
                    && !self.is_relative_literal_join(program, chain) =>
            {
                PythonSiteClass::Unbounded
            }
            class => class,
        }
    }

    fn is_relative_literal_join(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let node = unwrap_parentheses(node);
        match node.kind() {
            "binary_operator" => self.is_operator_join(node, chain),
            "call" => self.is_call_join(node, chain),
            "string" => match merged_pieces(self.interpolation_pieces(node)).as_slice() {
                [Piece::Expression(base), Piece::Text(suffix)] => {
                    self.is_whole_value(*base) && is_slash_and_relative_segment(suffix)
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn is_operator_join(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return false;
        };
        let Some(suffix) = self.analysis.const_string(right, chain, 0) else {
            return false;
        };
        let base_is_a_join_or_whole =
            self.is_whole_value(left) || self.is_relative_literal_join(left, chain);
        if self.analysis.operator_is(node, "/") {
            base_is_a_join_or_whole && is_relative_segment(&suffix)
        } else if self.analysis.operator_is(node, "+") {
            self.is_whole_value(left) && is_slash_and_relative_segment(&suffix)
        } else {
            false
        }
    }

    fn is_call_join(&self, call: Node<'t>, chain: &[ScopeRef<'t>]) -> bool {
        let Some(names) = call
            .child_by_field_name("function")
            .and_then(|function| self.analysis.dotted_names(function))
        else {
            return false;
        };
        let args = Args::of(call, self.analysis.source);
        if args.opaque {
            return false;
        }
        let positional: Vec<Node<'t>> = (0..args.positional_count())
            .filter_map(|index| args.get(index, ""))
            .collect();
        let is_conversion = WORD_CONVERSIONS
            .iter()
            .any(|expected| is_exactly(&names, expected));
        match positional.as_slice() {
            [inner] if is_conversion => self.is_relative_literal_join(*inner, chain),
            [base, segments @ ..] if ends_with(&names, &["os", "path", "join"]) => {
                !segments.is_empty()
                    && self.is_whole_value(*base)
                    && segments.iter().all(|segment| {
                        self.analysis
                            .const_string(*segment, chain, 0)
                            .is_some_and(|segment| is_relative_segment(&segment))
                    })
            }
            _ => false,
        }
    }

    fn is_whole_value(&self, node: Node<'t>) -> bool {
        let node = unwrap_parentheses(node);
        match node.kind() {
            "identifier" => true,
            "call" => {
                let is_conversion = node
                    .child_by_field_name("function")
                    .and_then(|function| self.analysis.dotted_names(function))
                    .is_some_and(|names| {
                        WORD_CONVERSIONS
                            .iter()
                            .any(|expected| is_exactly(&names, expected))
                    });
                let args = Args::of(node, self.analysis.source);
                is_conversion
                    && !args.opaque
                    && args.positional_count() == 1
                    && args
                        .get(0, "")
                        .is_some_and(|value| self.is_whole_value(value))
            }
            _ => false,
        }
    }

    fn word_site(&mut self, call: Node<'t>, pieces: &[Piece<'t>], chain: &[ScopeRef<'t>]) {
        let pieces = merged_pieces(pieces.to_vec());
        let class = match pieces.as_slice() {
            [Piece::Expression(_)] | [Piece::Text(_), Piece::Expression(_)]
                if is_bounded_part(&pieces, pieces.len() - 1) =>
            {
                self.analysis.param_class(&expressions_of(&pieces), chain)
            }
            _ => PythonSiteClass::Unbounded,
        };
        self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
    }

    fn has_path_ref(&self, call: Node<'t>, path: &PathValue) -> bool {
        let start = span_of(call).start;
        let file = path.relative_path();
        self.path_refs.iter().any(|reference| {
            reference.start == start
                && reference.kind == PythonPathKind::Subprocess
                && reference.anchor == path.anchor
                && reference.path == file
        })
    }

    fn record_keyword_command_words(&mut self, call: Node<'t>, command: &[Token<'t>]) {
        for token in command {
            if let Token::Literal(word) = token {
                if !word.starts_with('-') {
                    self.push_program_word(call, word.clone());
                }
            }
        }
    }

    fn record_cd_words(&mut self, call: Node<'t>, segment: &[Token<'t>]) {
        for token in segment {
            if let Token::Literal(word) = token {
                if !word.starts_with('-') && !word.contains(['$', '`']) && !is_redirection(word) {
                    self.push_program_word(call, word.clone());
                }
            }
        }
    }

    fn record_program_words(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        directory: &Directory<'t>,
    ) {
        for token in segment {
            if let Token::Literal(word) = token {
                if !word.starts_with('-') {
                    self.push_program_word(call, word.clone());
                    self.moved_program_word(call, word, directory);
                }
            }
        }
    }

    fn moved_program_word(&mut self, call: Node<'t>, word: &str, directory: &Directory<'t>) {
        let Directory::Known(base) = directory else {
            return;
        };
        if !word.contains('/') {
            return;
        }
        if let PathEval::Repo(path) = literal_path(word) {
            let moved = path.under(base.clone());
            if moved.anchor == PythonPathAnchor::Cwd {
                self.push_program_word(call, moved.relative_path());
            }
            self.push_path_ref(call, PythonPathKind::Subprocess, &moved);
        }
    }

    fn push_program_word(&mut self, call: Node<'t>, value: String) {
        let span = span_of(call);
        self.programs.push(PythonTestLiteral {
            value,
            start: span.start,
            end: span.end,
        });
    }

    fn record_module_flags(&mut self, call: Node<'t>, segment: &[Token<'t>]) {
        let positions = program_positions(segment);
        let is_program_position = |index: usize| {
            index == 0
                || positions.definite == Some(index)
                || matches!(segment.get(index.wrapping_sub(1)), Some(Token::Literal(flag)) if flag == "-m" || flag == "--")
        };
        let end = segment
            .iter()
            .enumerate()
            .position(|(index, token)| {
                is_program_position(index)
                    && matches!(token, Token::Literal(word) if PROGRAMS_WITH_ANOTHER_MODULE_FLAG.contains(&basename(word)))
            })
            .unwrap_or(segment.len());
        for pair in segment[..end].windows(2) {
            if let [Token::Literal(flag), Token::Literal(module)] = pair {
                if flag == "-m" && is_module_name(module) {
                    self.push_main_module(module, call);
                }
            }
        }
    }

    fn record_command_path(
        &mut self,
        call: Node<'t>,
        evaluated: PathEval,
        source: Option<Node<'t>>,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let evaluated = match (evaluated, cwd) {
            (PathEval::Repo(script), directory) if script.is_proven_relative() => match directory {
                Directory::Inherited => PathEval::Repo(script),
                Directory::Known(base) => PathEval::Repo(script.under(base.clone())),
                Directory::External => PathEval::External,
                Directory::Computed(cwd) => {
                    self.computed_directory_site(call, *cwd, chain);
                    PathEval::Repo(script)
                }
            },
            (evaluated, _) => evaluated,
        };
        self.record_path(
            call,
            evaluated,
            PythonPathKind::Subprocess,
            PythonSiteKind::SubprocessUnresolved,
            source,
            chain,
        );
    }

    fn command_path_argument(
        &mut self,
        call: Node<'t>,
        script: Node<'t>,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        let evaluated = self.analysis.eval_path(script, chain, 0);
        self.record_command_path(call, evaluated, Some(script), cwd, chain);
    }

    fn computed_directory_site(&mut self, call: Node<'t>, cwd: Node<'t>, chain: &[ScopeRef<'t>]) {
        let class = self.param_class(cwd, chain);
        self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
    }

    fn literal_main_module(
        &mut self,
        call: Node<'t>,
        module: &str,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        self.push_main_module(module, call);
        match cwd {
            Directory::Known(base) => {
                let module_path = module.replace('.', "/");
                let package_files = package_prefixes(module)
                    .into_iter()
                    .map(|package| format!("{package}/__init__.py"));
                let files = [
                    format!("{module_path}.py"),
                    format!("{module_path}/__main__.py"),
                ];
                for file in files.into_iter().chain(package_files) {
                    if let PathEval::Repo(file) = literal_path(&file) {
                        self.push_path_ref(
                            call,
                            PythonPathKind::Subprocess,
                            &file.under(base.clone()),
                        );
                    }
                }
            }
            Directory::Computed(cwd) => self.computed_directory_site(call, *cwd, chain),
            Directory::Inherited | Directory::External => {}
        }
    }

    fn python_module_option(
        &mut self,
        call: Node<'t>,
        module: Option<&Token<'t>>,
        cwd: &Directory<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        if let Directory::Computed(cwd) = cwd {
            if !matches!(module, Some(Token::Literal(_))) {
                self.computed_directory_site(call, *cwd, chain);
            }
        }
        match module {
            Some(Token::Literal(module)) => self.literal_main_module(call, module, cwd, chain),
            Some(Token::Expression(node)) => {
                let class = self.analysis.module_name_class(*node, chain);
                self.push_site(call, PythonSiteKind::ComputedMainModule, Some(class));
            }
            Some(Token::Word(pieces)) => {
                let class = self.analysis.param_class(&expressions_of(pieces), chain);
                self.push_site(call, PythonSiteKind::ComputedMainModule, Some(class));
            }
            _ => {}
        }
    }
}

fn decoded<'t>(raw: &str, is_raw: bool, part: Node<'t>) -> Vec<Piece<'t>> {
    if is_raw {
        return vec![Piece::Text(raw.to_string())];
    }
    let mut pieces = Vec::new();
    let mut value = String::with_capacity(raw.len());
    let mut characters = raw.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\\' {
            value.push(character);
            continue;
        }
        let Some(escaped) = characters.next() else {
            value.push('\\');
            continue;
        };
        match python_escape(escaped, &mut characters) {
            Escape::Decoded(decoded) => value.push(decoded),
            Escape::LineContinuation => {}
            Escape::Unknown => value.extend(['\\', escaped]),
            Escape::Undecodable => {
                pieces.push(Piece::Text(std::mem::take(&mut value)));
                pieces.push(Piece::Expression(part));
            }
        }
    }
    pieces.push(Piece::Text(value));
    pieces
}

fn merged_pieces(pieces: Vec<Piece<'_>>) -> Vec<Piece<'_>> {
    let mut merged: Vec<Piece<'_>> = Vec::new();
    for piece in pieces {
        match (merged.last_mut(), piece) {
            (_, Piece::Text(text)) if text.is_empty() => {}
            (Some(Piece::Text(last)), Piece::Text(text)) => last.push_str(&text),
            (_, piece) => merged.push(piece),
        }
    }
    merged
}

fn is_relative_segment(segment: &str) -> bool {
    let starts_a_drive = segment.chars().nth(1) == Some(':');
    !segment.is_empty()
        && !segment.starts_with(['/', '\\', '~'])
        && !starts_a_drive
        && !segment.split(['/', '\\']).any(|part| part == "..")
}

fn is_slash_and_relative_segment(suffix: &str) -> bool {
    suffix.strip_prefix('/').is_some_and(is_relative_segment)
}

fn is_word_boundary(character: char) -> bool {
    character.is_whitespace() || ";|&<>()".contains(character)
}

fn is_bounded_part(pieces: &[Piece<'_>], index: usize) -> bool {
    let starts_a_word = match index.checked_sub(1).map(|before| &pieces[before]) {
        None => true,
        Some(Piece::Expression(_)) => false,
        Some(Piece::Text(text)) => {
            let prefix = text.rsplit(is_word_boundary).next().unwrap_or_default();
            let is_literal = index == 1 || text.contains(is_word_boundary);
            is_literal && (prefix.is_empty() || prefix.ends_with('/'))
        }
    };
    let ends_a_word = match pieces.get(index + 1) {
        None => true,
        Some(Piece::Expression(_)) => false,
        Some(Piece::Text(text)) => text.starts_with(is_word_boundary),
    };
    starts_a_word && ends_a_word
}

fn expressions_of<'t>(pieces: &[Piece<'t>]) -> Vec<Node<'t>> {
    pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Expression(node) => Some(*node),
            Piece::Text(_) => None,
        })
        .collect()
}

fn argument_value<'a, 't>(pieces: &'a [Piece<'t>]) -> std::borrow::Cow<'a, [Piece<'t>]> {
    match pieces.split_first() {
        Some((Piece::Text(option), rest)) if option.starts_with('-') && option.contains('=') => {
            let (_, value) = option.split_once('=').unwrap_or_default();
            std::iter::once(Piece::Text(value.to_string()))
                .chain(rest.iter().cloned())
                .collect()
        }
        _ => std::borrow::Cow::Borrowed(pieces),
    }
}

fn command_source(names: &[String]) -> Option<&'static CommandSource> {
    PROCESS_CALLS
        .iter()
        .find(|(call, _)| ends_with(names, call))
        .map(|(_, source)| source)
}

struct Substitution<'t> {
    closer: char,
    depth: usize,
    insert_at: usize,
    body: Vec<Piece<'t>>,
}

impl<'t> Substitution<'t> {
    fn push_character(&mut self, character: char) {
        match self.body.last_mut() {
            Some(Piece::Text(text)) => text.push(character),
            _ => self.body.push(Piece::Text(character.to_string())),
        }
    }

    fn closes_at(&mut self, character: char) -> bool {
        match (self.closer, character) {
            (')', '(') => self.depth += 1,
            (')', ')') if self.depth > 0 => self.depth -= 1,
            (closer, character) if closer == character => return true,
            _ => {}
        }
        false
    }
}

#[derive(Default)]
struct SubstitutionScan<'t> {
    open: Option<Substitution<'t>>,
    escaped: bool,
    previous: Option<char>,
}

impl<'t> SubstitutionScan<'t> {
    fn push_expression(&mut self, node: Node<'t>) {
        self.escaped = false;
        self.previous = None;
        if let Some(open) = &mut self.open {
            open.body.push(Piece::Expression(node));
        }
    }

    fn push_character(
        &mut self,
        character: char,
        quote: Option<char>,
        tokens: &[Token<'t>],
    ) -> Option<Substitution<'t>> {
        let escaped = std::mem::take(&mut self.escaped);
        let previous = self.previous.replace(character);
        if quote == Some('\'') {
            if let Some(open) = &mut self.open {
                open.push_character(character);
            }
            return None;
        }
        if let Some(open) = &mut self.open {
            if !escaped && open.closes_at(character) {
                return self.open.take();
            }
            open.push_character(character);
            self.escaped = !escaped && character == '\\';
            return None;
        }
        self.escaped = !escaped && character == '\\';
        let closer = match character {
            '`' if !escaped => '`',
            '(' if !escaped && previous == Some('$') => ')',
            _ => return None,
        };
        self.open = Some(Substitution {
            closer,
            depth: 0,
            insert_at: segment_start(tokens),
            body: Vec::new(),
        });
        None
    }
}

fn shell_tokens(pieces: Vec<Piece<'_>>) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut word = Word::default();
    let mut quote: Option<char> = None;
    let mut separator = String::new();
    let mut substitutions = 0usize;
    let mut scan = SubstitutionScan::default();
    for piece in pieces {
        match piece {
            Piece::Expression(node) => {
                push_separator(&mut tokens, &mut separator);
                scan.push_expression(node);
                word.push_expression(node)
            }
            Piece::Text(content) => {
                let mut characters = content.chars().peekable();
                while let Some(character) = characters.next() {
                    let next = characters.peek();
                    let role = match quote {
                        Some(_) => Role::Word,
                        None => unquoted_role(&word, substitutions, character, next),
                    };
                    if role != Role::Operator {
                        push_separator(&mut tokens, &mut separator);
                    }
                    if let Some(closed) = scan.push_character(character, quote, &tokens) {
                        let body = shell_tokens(closed.body)
                            .into_iter()
                            .chain([Token::Separator(Operator::Sequence)]);
                        tokens.splice(closed.insert_at..closed.insert_at, body);
                    }
                    match (quote, role) {
                        (Some(open), _) if open == character => quote = None,
                        (Some(_), _) => word.push_character(character),
                        (None, Role::Quote) => {
                            quote = Some(character);
                            word.started = true;
                        }
                        (None, Role::Operator) => {
                            tokens.extend(word.finish());
                            separator.push(character);
                        }
                        (None, Role::Subshell(operator)) => {
                            tokens.extend(word.finish());
                            tokens.push(Token::Separator(operator));
                        }
                        (None, Role::Space) => tokens.extend(word.finish()),
                        (None, Role::Redirection) => {
                            if !is_redirection_prefix(&word) {
                                tokens.extend(word.finish());
                            }
                            word.push_character(character);
                        }
                        (None, Role::Word) => {
                            substitutions = match character {
                                '(' => substitutions + 1,
                                ')' => substitutions.saturating_sub(1),
                                _ => substitutions,
                            };
                            word.push_character(character);
                        }
                    }
                }
            }
        }
    }
    tokens.extend(word.finish());
    push_separator(&mut tokens, &mut separator);
    tokens
}

#[derive(PartialEq)]
enum Role {
    Word,
    Quote,
    Space,
    Operator,
    Redirection,
    Subshell(Operator),
}

fn unquoted_role(
    word: &Word<'_>,
    substitutions: usize,
    character: char,
    next: Option<&char>,
) -> Role {
    let is_redirection_ampersand =
        character == '&' && (word.text.ends_with(['>', '<']) || next == Some(&'>'));
    let opens_substitution = character == '(' && word.text.ends_with('$');
    match character {
        '\'' | '"' => Role::Quote,
        '&' if is_redirection_ampersand => Role::Word,
        '(' if opens_substitution || substitutions > 0 => Role::Word,
        ')' if substitutions > 0 => Role::Word,
        '(' => Role::Subshell(Operator::OpenSubshell),
        ')' => Role::Subshell(Operator::CloseSubshell),
        ';' | '&' | '|' | '\n' => Role::Operator,
        '>' | '<' if substitutions == 0 => Role::Redirection,
        space if space.is_whitespace() => Role::Space,
        _ => Role::Word,
    }
}

fn is_redirection_prefix(word: &Word<'_>) -> bool {
    !word.has_expressions()
        && word
            .text
            .chars()
            .all(|character| character.is_ascii_digit() || matches!(character, '&' | '>' | '<'))
}

fn in_combination(targets: &[CdTarget], combination: usize) -> Vec<&CdTarget> {
    targets
        .iter()
        .enumerate()
        .filter(|(position, _)| combination & (1 << position) != 0)
        .map(|(_, target)| target)
        .collect()
}

fn moved_to<'t>(base: &Directory<'t>, target: &CdTarget) -> Option<Directory<'t>> {
    match (target, base) {
        (CdTarget::Path(target), Directory::Known(base)) => {
            Some(Directory::Known(target.clone().under(base.clone())))
        }
        (CdTarget::Path(target), Directory::Inherited) => Some(Directory::Known(target.clone())),
        (CdTarget::External, _) => Some(Directory::External),
        _ => None,
    }
}

fn is_same(left: &Directory<'_>, right: &Directory<'_>) -> bool {
    match (left, right) {
        (Directory::Known(left), Directory::Known(right)) => left == right,
        (Directory::External, Directory::External) => true,
        _ => false,
    }
}

fn leading_keywords(segment: &[Token<'_>]) -> usize {
    segment
        .iter()
        .take_while(|token| matches!(token, Token::Literal(word) if COMMAND_KEYWORDS.contains(&word.as_str())))
        .count()
}

fn without_redirections<'t>(segment: &[Token<'t>]) -> (Vec<Token<'t>>, Vec<Token<'t>>) {
    let mut command = Vec::new();
    let mut targets = Vec::new();
    let mut tokens = segment.iter();
    while let Some(token) = tokens.next() {
        let Token::Literal(word) = token else {
            command.push(token.clone());
            continue;
        };
        if !is_redirection(word) {
            command.push(token.clone());
            continue;
        }
        match redirection_target(word) {
            RedirectionTarget::Attached(target) => targets.push(Token::Literal(target.to_string())),
            RedirectionTarget::Duplicate => {}
            RedirectionTarget::Next => targets.extend(tokens.next().cloned()),
        }
    }
    (command, targets)
}

enum RedirectionTarget<'a> {
    Attached(&'a str),
    Duplicate,
    Next,
}

fn redirection_target(word: &str) -> RedirectionTarget<'_> {
    let operator = word
        .trim_start_matches(|character: char| character.is_ascii_digit())
        .trim_start_matches('&')
        .trim_start_matches(['>', '<']);
    let duplicates = operator.starts_with('&');
    let target = operator.trim_start_matches(['&', '|']);
    let is_descriptor = target == "-" || target.chars().all(|character| character.is_ascii_digit());
    match target {
        "" => RedirectionTarget::Next,
        _ if duplicates && is_descriptor => RedirectionTarget::Duplicate,
        target => RedirectionTarget::Attached(target),
    }
}

fn push_separator(tokens: &mut Vec<Token<'_>>, separator: &mut String) {
    if separator.is_empty() {
        return;
    }
    let operators = std::mem::take(separator);
    let single = operators.replace("&&", "").replace("||", "");
    let operator = if single.contains(['|', '&']) {
        Operator::Concurrent
    } else if operators.contains("||") {
        Operator::Alternative
    } else {
        Operator::Sequence
    };
    tokens.push(Token::Separator(operator));
}

fn segment_start(tokens: &[Token<'_>]) -> usize {
    tokens
        .iter()
        .rposition(|token| matches!(token, Token::Separator(_)))
        .map_or(0, |separator| separator + 1)
}

fn segments<'a, 't>(tokens: &'a [Token<'t>]) -> Vec<(&'a [Token<'t>], Option<Operator>)> {
    let mut segments = Vec::new();
    let mut start = 0;
    for (index, token) in tokens.iter().enumerate() {
        if let Token::Separator(operator) = token {
            segments.push((&tokens[start..index], Some(*operator)));
            start = index + 1;
        }
    }
    segments.push((&tokens[start..], None));
    segments
}

fn cd_arguments<'a, 't>(segment: &'a [Token<'t>]) -> Option<&'a [Token<'t>]> {
    match segment {
        [Token::Literal(program), arguments @ ..] if program == "cd" => Some(arguments),
        [Token::Literal(prefix), Token::Literal(program), arguments @ ..]
            if ["builtin", "command"].contains(&prefix.as_str()) && program == "cd" =>
        {
            Some(arguments)
        }
        _ => None,
    }
}

fn package_prefixes(module: &str) -> Vec<String> {
    let parts: Vec<&str> = module.split('.').collect();
    (1..=parts.len())
        .map(|count| parts[..count].join("/"))
        .collect()
}

fn is_redirection(word: &str) -> bool {
    word.trim_start_matches(|character: char| character.is_ascii_digit())
        .starts_with(['>', '<', '&'])
}

fn has_command_substitution(word: &str) -> bool {
    word.contains("$(") || word.contains('`')
}

fn data_path(word: &str, cwd: &Directory<'_>) -> Option<PathValue> {
    let word = word.trim_matches(['(', ')', '"', '\'']);
    if !word.contains(['/', '.']) || has_shell_expansion(word) {
        return None;
    }
    let PathEval::Repo(path) = literal_path(word) else {
        return None;
    };
    if path.is_directory_of_the_file_or_an_ancestor() {
        return None;
    }
    match cwd {
        Directory::Inherited => Some(path),
        Directory::Known(base) => Some(path.under(base.clone())),
        Directory::External | Directory::Computed(_) => None,
    }
}

fn cwd_data_path(path: PathValue, cwd: &Directory<'_>) -> Option<PathValue> {
    if path.anchor != PythonPathAnchor::Cwd || path.is_directory_of_the_file_or_an_ancestor() {
        return None;
    }
    if !path.is_proven_relative() {
        return Some(path);
    }
    match cwd {
        Directory::Inherited => Some(path),
        Directory::Known(base) => Some(path.under(base.clone())),
        Directory::External | Directory::Computed(_) => None,
    }
}

fn has_shell_expansion(word: &str) -> bool {
    word.contains(['$', '`', '~'])
}

fn option_cluster(option: &str) -> OptionCluster {
    if option.starts_with("--") {
        return OptionCluster::Skip(1);
    }
    let letters = &option[1..];
    for (position, letter) in letters.char_indices() {
        let rest = &letters[position + letter.len_utf8()..];
        match letter {
            'm' => return OptionCluster::Module((!rest.is_empty()).then(|| rest.to_string())),
            'c' => return OptionCluster::Command,
            'W' | 'X' => return OptionCluster::Skip(if rest.is_empty() { 2 } else { 1 }),
            _ => {}
        }
    }
    OptionCluster::Skip(1)
}

fn shell_script<'a, 't>(arguments: &'a [Token<'t>]) -> Option<&'a Token<'t>> {
    let mut index = 0;
    while let Some(token) = arguments.get(index) {
        match token {
            Token::Literal(word) if word.starts_with(['-', '+']) => {
                index += if shell_option_takes_a_name(word) {
                    2
                } else {
                    1
                };
            }
            script => return Some(script),
        }
    }
    None
}

fn shell_option_takes_a_name(option: &str) -> bool {
    !option.starts_with("--") && option[1..].contains(['o', 'O'])
}

fn is_command_flag(option: &str) -> bool {
    option.starts_with('-') && !option.starts_with("--") && option.contains('c')
}

fn basename(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn is_python_name(word: &str) -> bool {
    let name = basename(word);
    let is_version = |rest: &str| rest.chars().all(|c| c.is_ascii_digit() || c == '.');
    name == "py"
        || name.strip_prefix("python").is_some_and(is_version)
        || name.strip_prefix("pypy").is_some_and(is_version)
}

struct ProgramPositions {
    possible: Vec<usize>,
    definite: Option<usize>,
}

fn program_positions(segment: &[Token<'_>]) -> ProgramPositions {
    let mut positions = ProgramPositions {
        possible: vec![0],
        definite: None,
    };
    let Some(wrapper) = WRAPPERS
        .iter()
        .find(|wrapper| starts_with_words(segment, wrapper))
    else {
        return positions;
    };
    let mut after_option = false;
    for (index, token) in segment.iter().enumerate().skip(wrapper.len()) {
        let Token::Literal(word) = token else {
            positions.possible.push(index);
            positions.definite = (!after_option).then_some(index);
            break;
        };
        let is_option = word.starts_with('-');
        let is_assignment = !is_option && !after_option && word.contains('=');
        if is_option {
            after_option = !word.contains('=');
            continue;
        }
        if is_assignment {
            continue;
        }
        positions.possible.push(index);
        if !after_option {
            positions.definite = Some(index);
            break;
        }
        after_option = false;
    }
    positions
}

fn starts_with_words(segment: &[Token<'_>], words: &[&str]) -> bool {
    segment.len() > words.len()
        && words.iter().zip(segment).all(|(expected, token)| {
            matches!(token, Token::Literal(word) if basename(word) == *expected)
        })
}

fn is_container(value: Node<'_>) -> bool {
    matches!(unwrap_parentheses(value).kind(), "list" | "tuple")
}

fn extended_values<'t>(uses: &[ContainerUse<'t>]) -> Vec<Node<'t>> {
    uses.iter()
        .filter_map(|usage| match usage {
            ContainerUse::Extended(value) => Some(*value),
            _ => None,
        })
        .collect()
}

fn enclosing_block(value: Node<'_>) -> Option<Node<'_>> {
    value.parent()?.parent()?.parent()
}
