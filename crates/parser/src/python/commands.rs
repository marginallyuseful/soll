use tree_sitter::Node;

use super::analysis::{ends_with, is_exactly, ScopeRef};
use super::extract::span_of;
use super::literals::is_module_name;
use super::paths::{literal_path, PathEval};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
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

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

const PROGRAMS_WITH_ANOTHER_MODULE_FLAG: &[&str] =
    &["git", "pytest", "py.test", "hg", "svn", "docker"];

enum Token<'t> {
    Literal(String),
    Expression(Node<'t>),
    Separator,
}

enum Command<'t> {
    Tokens {
        tokens: Vec<Token<'t>>,
        opaque: bool,
    },
    Unknown,
}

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
    prefix: Option<String>,
    expressions: Vec<Node<'t>>,
    started: bool,
}

impl<'t> Word<'t> {
    fn push_expression(&mut self, node: Node<'t>) {
        if self.expressions.is_empty() {
            self.prefix = Some(self.text.clone());
        }
        self.expressions.push(node);
        self.started = true;
    }

    fn finish(&mut self, whole: Node<'t>) -> Option<Token<'t>> {
        let word = std::mem::take(self);
        if !word.started {
            return None;
        }
        Some(match (word.expressions.as_slice(), word.prefix) {
            ([], _) => Token::Literal(word.text),
            ([single], _) if word.text.is_empty() => Token::Expression(*single),
            (_, Some(prefix)) if is_python_name(&prefix) => Token::Literal(prefix),
            _ => Token::Expression(whole),
        })
    }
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
        let cwd = args.keyword("cwd");
        match source {
            CommandSource::Single => {
                let command = args
                    .get(0, "args")
                    .or_else(|| args.get(0, "command"))
                    .or_else(|| args.get(0, "cmd"));
                self.scan_command_node(call, command, args.opaque, cwd, chain);
            }
            CommandSource::ArgvList { index } => {
                let argv = args
                    .get(*index, "args")
                    .or_else(|| args.get(*index, "argv"));
                self.scan_command_node(call, argv, args.opaque, cwd, chain);
            }
            CommandSource::Positional { skip } => {
                let tokens: Vec<Token<'t>> = (*skip..args.positional_count())
                    .filter_map(|index| args.get(index, ""))
                    .map(|node| self.token_of(node, chain))
                    .collect();
                self.scan_command(call, &tokens, args.opaque, cwd, chain);
            }
        }
    }

    fn scan_command_node(
        &mut self,
        call: Node<'t>,
        node: Option<Node<'t>>,
        opaque: bool,
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        let Some(node) = node else {
            if opaque {
                self.unbounded_subprocess_site(call);
            }
            return;
        };
        match self.command(node, chain, 0) {
            Command::Tokens { tokens, opaque } => {
                self.scan_command(call, &tokens, opaque, cwd, chain)
            }
            Command::Unknown => {
                let class = self.param_class(node, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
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
        match self.analysis.const_string(node, chain, 0) {
            Some(literal) => Token::Literal(literal),
            None => Token::Expression(node),
        }
    }

    fn command(&self, node: Node<'t>, chain: &[ScopeRef<'t>], depth: usize) -> Command<'t> {
        if depth > 8 {
            return Command::Unknown;
        }
        let node = unwrap_parentheses(node);
        if let Some(literal) = self.analysis.const_string(node, chain, 0) {
            return Command::Tokens {
                tokens: shell_tokens(vec![Piece::Text(literal)], node),
                opaque: false,
            };
        }
        match node.kind() {
            "list" | "tuple" => Command::Tokens {
                tokens: named_children(node)
                    .into_iter()
                    .map(|element| self.token_of(element, chain))
                    .collect(),
                opaque: false,
            },
            "string" => Command::Tokens {
                tokens: shell_tokens(self.interpolation_pieces(node), node),
                opaque: false,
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

    fn interpolation_pieces(&self, node: Node<'t>) -> Vec<Piece<'t>> {
        named_children(node)
            .into_iter()
            .filter_map(|part| match part.kind() {
                "string_content" => Some(Piece::Text(text(part, self.analysis.source).to_string())),
                "escape_interpolation" => Some(Piece::Text(
                    text(part, self.analysis.source).chars().take(1).collect(),
                )),
                "interpolation" => part
                    .child_by_field_name("expression")
                    .map(Piece::Expression),
                _ => None,
            })
            .collect()
    }

    fn is_interpreter(&self, token: &Token<'t>) -> bool {
        match token {
            Token::Literal(word) => is_python_name(word),
            Token::Expression(node) => self
                .analysis
                .dotted_names(*node)
                .is_some_and(|names| is_exactly(&names, &["sys", "executable"])),
            Token::Separator => false,
        }
    }

    fn scan_command(
        &mut self,
        call: Node<'t>,
        tokens: &[Token<'t>],
        opaque: bool,
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        if opaque && tokens.is_empty() {
            self.unbounded_subprocess_site(call);
            return;
        }
        let segments: Vec<&[Token<'t>]> = tokens
            .split(|token| matches!(token, Token::Separator))
            .filter(|segment| !segment.is_empty())
            .collect();
        let last = segments.len().saturating_sub(1);
        for (index, segment) in segments.into_iter().enumerate() {
            self.scan_segment(call, segment, opaque && index == last, cwd, chain);
        }
    }

    fn scan_segment(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        opaque: bool,
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        if self.scan_shell_command(call, segment, cwd, chain) {
            return;
        }
        let Some(interpreter) = segment.iter().position(|token| self.is_interpreter(token)) else {
            self.scan_other_program(call, segment, chain);
            return;
        };
        let mut index = interpreter + 1;
        while let Some(token) = segment.get(index) {
            match token {
                Token::Literal(option) if option.starts_with('-') && option.len() > 1 => {
                    match option_cluster(option) {
                        OptionCluster::Module(Some(module)) => {
                            return self.push_main_module(&module, call)
                        }
                        OptionCluster::Module(None) => {
                            return self.python_module_option(call, segment.get(index + 1), chain)
                        }
                        OptionCluster::Command => return self.unbounded_subprocess_site(call),
                        OptionCluster::Skip(count) => index += count,
                    }
                }
                Token::Literal(script) => {
                    return self.record_command_path(call, literal_path(script), None, cwd, chain)
                }
                Token::Expression(script) => {
                    return self.command_path_argument(call, *script, cwd, chain)
                }
                Token::Separator => break,
            }
        }
        if opaque {
            self.unbounded_subprocess_site(call);
        }
    }

    fn scan_shell_command(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        cwd: Option<Node<'t>>,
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
            Some(flag) => match segment.get(flag + 1) {
                Some(Token::Literal(script)) => {
                    let tokens = shell_tokens(vec![Piece::Text(script.clone())], call);
                    self.scan_command(call, &tokens, false, cwd, chain);
                }
                Some(Token::Expression(node)) => {
                    self.scan_command_node(call, Some(*node), false, cwd, chain)
                }
                _ => {}
            },
        }
        true
    }

    fn scan_shell_script(
        &mut self,
        call: Node<'t>,
        arguments: &[Token<'t>],
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        match shell_script(arguments) {
            Some(Token::Literal(path)) => {
                self.record_command_path(call, literal_path(path), None, cwd, chain)
            }
            Some(Token::Expression(node)) => self.command_path_argument(call, *node, cwd, chain),
            _ => {}
        }
    }

    fn scan_other_program(
        &mut self,
        call: Node<'t>,
        segment: &[Token<'t>],
        chain: &[ScopeRef<'t>],
    ) {
        match segment.first() {
            Some(Token::Expression(program)) => {
                let class = self.param_class(*program, chain);
                self.push_site(call, PythonSiteKind::SubprocessUnresolved, Some(class));
            }
            Some(Token::Literal(_)) => {
                self.record_program_words(call, segment);
                self.record_module_flags(call, segment);
            }
            _ => {}
        }
    }

    fn record_program_words(&mut self, call: Node<'t>, segment: &[Token<'t>]) {
        let span = span_of(call);
        for token in segment {
            if let Token::Literal(word) = token {
                if !word.starts_with('-') {
                    self.programs.push(PythonTestLiteral {
                        value: word.clone(),
                        start: span.start,
                        end: span.end,
                    });
                }
            }
        }
    }

    fn record_module_flags(&mut self, call: Node<'t>, segment: &[Token<'t>]) {
        let end = segment
            .iter()
            .position(|token| {
                matches!(token, Token::Literal(word) if PROGRAMS_WITH_ANOTHER_MODULE_FLAG.contains(&basename(word)))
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
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        let (evaluated, source) = match (evaluated, cwd) {
            (PathEval::Repo(script), Some(cwd)) if script.anchor == PythonPathAnchor::Cwd => {
                match self.analysis.eval_path(cwd, chain, 0) {
                    PathEval::Repo(directory) => (PathEval::Repo(script.under(directory)), source),
                    other => (other, Some(cwd)),
                }
            }
            (evaluated, _) => (evaluated, source),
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
        cwd: Option<Node<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        let evaluated = self.analysis.eval_path(script, chain, 0);
        self.record_command_path(call, evaluated, Some(script), cwd, chain);
    }

    fn python_module_option(
        &mut self,
        call: Node<'t>,
        module: Option<&Token<'t>>,
        chain: &[ScopeRef<'t>],
    ) {
        match module {
            Some(Token::Literal(module)) => self.push_main_module(module, call),
            Some(Token::Expression(node)) => {
                let class = self.analysis.module_name_class(*node, chain);
                self.push_site(call, PythonSiteKind::ComputedMainModule, Some(class));
            }
            _ => {}
        }
    }
}

fn command_source(names: &[String]) -> Option<&'static CommandSource> {
    PROCESS_CALLS
        .iter()
        .find(|(call, _)| ends_with(names, call))
        .map(|(_, source)| source)
}

fn shell_tokens<'t>(pieces: Vec<Piece<'t>>, whole: Node<'t>) -> Vec<Token<'t>> {
    let mut tokens = Vec::new();
    let mut word = Word::default();
    let mut quote: Option<char> = None;
    for piece in pieces {
        match piece {
            Piece::Expression(node) => word.push_expression(node),
            Piece::Text(content) => {
                for character in content.chars() {
                    match (quote, character) {
                        (Some(open), close) if open == close => quote = None,
                        (Some(_), other) => word.text.push(other),
                        (None, '\'' | '"') => {
                            quote = Some(character);
                            word.started = true;
                        }
                        (None, ';' | '&' | '|' | '\n') => {
                            tokens.extend(word.finish(whole));
                            if !matches!(tokens.last(), Some(Token::Separator)) {
                                tokens.push(Token::Separator);
                            }
                        }
                        (None, space) if space.is_whitespace() => {
                            tokens.extend(word.finish(whole));
                        }
                        (None, other) => {
                            word.text.push(other);
                            word.started = true;
                        }
                    }
                }
            }
        }
    }
    tokens.extend(word.finish(whole));
    tokens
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
