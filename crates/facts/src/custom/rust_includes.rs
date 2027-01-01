//! `RustIncludeCollector` records the files that a Rust file pulls in with `include!`, `include_str!` and `include_bytes!`.

use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};
use soll_parser::rust::{leaf_text as path_text, path_attribute, unraw, PathAttribute};
use tree_sitter::Node;

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Annotation key of the include references of a file.
///
/// Each key is `<kind>:<path>` and each value is the macro name. The kind is
/// `Relative` (a path relative to the directory of the file), `Manifest` (a path
/// below `CARGO_MANIFEST_DIR`), `OutDir` (an argument that names `OUT_DIR`) or `Unresolved`
/// (any other argument, kept as its source text). The key `Hidden:path` marks a
/// `path =` that the module walk cannot follow: one in the tokens of a macro call or a
/// `macro_rules!` body, an attribute built from fragments, a `cfg_attr` path on an inline
/// module, or a `#[path]` inline module with a macro call in its body. An include in a `macro_rules!`
/// body has the key `Macro:<macro>:<kind>:<path>`, a call of another macro in a
/// `macro_rules!` body has the key `Macro:<macro>:Call:<called>`, and each other
/// macro call of the file has the key `Call:<macro>`. A call of an include alias
/// has the include key and the call key of the alias name.
///
/// `Read:<path>` names a file or directory below `CARGO_MANIFEST_DIR` outside an include, as in
/// `Path::new(env!("CARGO_MANIFEST_DIR")).join("data")`. The path ends before the first segment
/// that is not a literal. A file that uses `CARGO_MANIFEST_DIR` without a literal segment can add
/// the segment later, so each of its literals with `..` also gives a `Read:` key.
///
/// A file counts as a user of Cargo when it has a literal with the program name or a subcommand,
/// because other commands also have a `-p` flag, for example `mkdir -p`.
///
/// `CargoPackage:<name>` and `CargoBin:<name>` name the literal after the `-p`, `--package` or
/// `--bin` argument of a command. `CargoAny:` stands for such an argument without a literal in a
/// file that runs Cargo.
pub const RUST_INCLUDES: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.includes", TypeTag::HashMapStringString);

static RUST_LANGUAGES: &[Language] = &[Language::Rust];

const INCLUDE_MACROS: [&str; 3] = ["include", "include_str", "include_bytes"];

const MAX_EXPRESSION_DEPTH: usize = 16;

/// Records the include macros of a Rust file, at any depth of the syntax tree.
#[derive(Debug, Default)]
pub struct RustIncludeCollector;

impl RustIncludeCollector {
    /// Creates a new `RustIncludeCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl FactCollector for RustIncludeCollector {
    fn name(&self) -> &str {
        "RustInclude"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::Rust { tree } = &ctx.ast else {
            return CollectorOutput::default();
        };
        let mut includes: HashMap<String, String> = HashMap::new();
        let source = ctx.source.as_bytes();
        let aliases = include_aliases(tree.root_node(), source);
        collect_includes(tree.root_node(), source, &aliases, &mut includes);
        collect_runtime_inputs(tree.root_node(), ctx.source, &aliases, &mut includes);
        let mut output = CollectorOutput::default();
        if !includes.is_empty() {
            output.annotations.set_map(&RUST_INCLUDES, &includes);
        }
        output
    }
}

fn include_aliases(root: Node<'_>, source: &[u8]) -> HashMap<String, &'static str> {
    let mut aliases = HashMap::new();
    let mut stack = vec![root];
    let mut uses: Vec<(Node<'_>, String)> = Vec::new();
    while let Some(node) = stack.pop() {
        if node.kind() == "use_declaration" {
            uses.extend(
                node.child_by_field_name("argument")
                    .map(|argument| (argument, String::new())),
            );
            continue;
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    while let Some((node, prefix)) = uses.pop() {
        match node.kind() {
            "use_as_clause" => {
                if let (Some(path), Some(alias)) = (
                    node.child_by_field_name("path")
                        .and_then(|n| path_text(n, source)),
                    node.child_by_field_name("alias")
                        .and_then(|n| text(n, source))
                        .map(unraw),
                ) {
                    if let Some(name) = std_include_macro(&format!("{prefix}{path}")) {
                        aliases.insert(alias.to_owned(), name);
                    }
                }
            }
            "scoped_use_list" => {
                let path = node
                    .child_by_field_name("path")
                    .and_then(|n| path_text(n, source))
                    .unwrap_or_default();
                if let Some(list) = node.child_by_field_name("list") {
                    let nested = format!("{prefix}{path}::");
                    let mut cursor = list.walk();
                    uses.extend(
                        list.named_children(&mut cursor)
                            .map(|child| (child, nested.clone())),
                    );
                }
            }
            "use_list" => {
                let mut cursor = node.walk();
                uses.extend(
                    node.named_children(&mut cursor)
                        .map(|child| (child, prefix.clone())),
                );
            }
            _ => {}
        }
    }
    aliases
}

const PACKAGE_FLAGS: [&str; 2] = ["-p", "--package"];

const BIN_FLAG: &str = "--bin";

/// The start of a statement that drops its value, as `let _ = env!("CARGO_MANIFEST_DIR");`.
const DISCARDED: [Token<'static>; 3] = [Token::Text("let"), Token::Text("_"), Token::Text("=")];

const CARGO_SUBCOMMANDS: [&str; 8] = [
    "bench", "build", "check", "install", "nextest", "run", "rustc", "test",
];

/// Records the `Read:`, `CargoPackage:` and `CargoBin:` keys of a file.
///
/// It reads the tokens in source order, because the arguments of a macro call such as `assert!`
/// have no expression nodes.
fn collect_runtime_inputs(
    root: Node<'_>,
    source: &str,
    aliases: &HashMap<String, &'static str>,
    includes: &mut HashMap<String, String>,
) {
    let reads = source.contains("CARGO_MANIFEST_DIR");
    let commands =
        source.contains("\"-p\"") || source.contains("\"--package") || source.contains("\"--bin");
    if !reads && !commands {
        return;
    }
    let tokens = flat_tokens(root, source.as_bytes());
    let runs_cargo = tokens
        .iter()
        .any(|token| matches!(token, Token::Literal("cargo" | "CARGO")));
    let names_cargo = runs_cargo
        || tokens
            .iter()
            .any(|token| matches!(token, Token::Literal(word) if CARGO_SUBCOMMANDS.contains(word)));
    let mut open_root = false;
    for at in 0..tokens.len() {
        if reads
            && tokens[at..].starts_with(&MANIFEST_DIR_CALL)
            && !tokens[..at].ends_with(&DISCARDED)
        {
            if let Some(path) = manifest_read(&tokens, at, aliases) {
                open_root |= path.is_empty();
                includes.insert(format!("Read:{path}"), "read".to_owned());
            }
        }
        if commands {
            match cargo_argument(&tokens, at) {
                Some((kind, Some(name))) if names_cargo => {
                    includes.insert(format!("{kind}:{name}"), "cargo".to_owned());
                }
                Some((_, None)) if runs_cargo => {
                    includes.insert("CargoAny:".to_owned(), "cargo".to_owned());
                }
                _ => {}
            }
        }
    }
    if open_root {
        for path in tokens.iter().filter_map(|token| parent_path(*token)) {
            includes.insert(format!("Read:{path}"), "read".to_owned());
        }
    }
}

/// The path of a literal that goes up from a root, as `../../LICENSE` in `"{ROOT}/../../LICENSE"`.
/// It ends before the folder of the next placeholder.
fn parent_path(token: Token<'_>) -> Option<&str> {
    let Token::Literal(literal) = token else {
        return None;
    };
    let path = &literal[literal.find("..")?..];
    let known = match path.find('{') {
        Some(placeholder) => &path[..path[..placeholder].rfind('/')?],
        None => path,
    };
    (known == ".." || known.starts_with("../")).then_some(known)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'s> {
    Text(&'s str),
    Literal(&'s str),
}

const MANIFEST_DIR_CALL: [Token<'static>; 4] = [
    Token::Text("env"),
    Token::Text("!"),
    Token::Text("("),
    Token::Literal("CARGO_MANIFEST_DIR"),
];

/// The leaf tokens of a tree without comments. A string literal is one token.
fn flat_tokens<'s>(root: Node<'_>, source: &'s [u8]) -> Vec<Token<'s>> {
    let mut tokens = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind().ends_with("comment") {
            continue;
        }
        if matches!(node.kind(), "string_literal" | "raw_string_literal") {
            tokens.push(literal_token(text(node, source).unwrap_or_default()));
            continue;
        }
        if node.child_count() == 0 {
            tokens.extend(text(node, source).map(Token::Text));
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
    tokens
}

/// The value of a string literal. A literal with an escape stays a text token.
fn literal_token(raw: &str) -> Token<'_> {
    let quoted = match raw.strip_prefix('r') {
        Some(rest) => rest.trim_matches('#'),
        None if raw.contains('\\') => return Token::Text(raw),
        None => raw,
    };
    quoted
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .map_or(Token::Text(raw), Token::Literal)
}

/// The path that the expression around the `env!("CARGO_MANIFEST_DIR")` at `at` names, without
/// its leading `/`. Returns `None` inside an include macro, which has its own key.
fn manifest_read(
    tokens: &[Token<'_>],
    at: usize,
    aliases: &HashMap<String, &'static str>,
) -> Option<String> {
    let mut before = at;
    while before >= 2 && tokens[before - 1] == Token::Text("::") {
        before -= 2;
    }
    let calls = enclosing_macros(&tokens[..before]);
    if calls
        .iter()
        .any(|name| INCLUDE_MACROS.contains(name) || aliases.contains_key(*name))
    {
        return None;
    }
    let in_concat = matches!(
        tokens[..before],
        [
            ..,
            Token::Text("concat"),
            Token::Text("!"),
            Token::Text("(")
        ]
    );
    let mut rest = &tokens[at + MANIFEST_DIR_CALL.len()..];
    if let [Token::Text(","), after @ ..] = rest {
        rest = after;
    }
    if let [Token::Text(")"), after @ ..] = rest {
        rest = after;
    }
    let mut path = String::new();
    if in_concat {
        while let [Token::Text(","), Token::Literal(part), after @ ..] = rest {
            path.push_str(part);
            rest = after;
        }
        // A part that is not a literal can end inside a segment, as in `"/data", $suffix`.
        if matches!(rest, [Token::Text(","), next, ..] if *next != Token::Text(")")) {
            path.truncate(path.rfind('/').unwrap_or(0));
        }
    } else {
        loop {
            rest = match rest {
                [Token::Text(")" | ","), after @ ..] => after,
                [Token::Text("."), Token::Text("join"), Token::Text("("), Token::Literal(part), after @ ..] =>
                {
                    path.push('/');
                    path.push_str(part);
                    after
                }
                [Token::Text("."), Token::Text("parent"), Token::Text("("), Token::Text(")"), after @ ..] =>
                {
                    path.push_str("/..");
                    after
                }
                [Token::Text("."), Token::Text("unwrap"), Token::Text("("), Token::Text(")"), after @ ..] => {
                    after
                }
                [Token::Text("."), Token::Text("expect"), Token::Text("("), Token::Literal(_), after @ ..] => {
                    after
                }
                _ => break,
            };
        }
    }
    Some(path.trim_start_matches('/').to_owned())
}

/// The names of the macro calls whose argument list is open at the end of `tokens`.
fn enclosing_macros<'s>(tokens: &[Token<'s>]) -> Vec<&'s str> {
    let mut names = Vec::new();
    let mut closed = 0usize;
    for (index, token) in tokens.iter().enumerate().rev() {
        match token {
            Token::Text(")" | "]" | "}") => closed += 1,
            Token::Text("(" | "[" | "{") if closed > 0 => closed -= 1,
            Token::Text("(" | "[" | "{") => {
                if let [.., Token::Text(name), Token::Text("!")] = tokens[..index] {
                    names.push(name);
                }
            }
            Token::Text(";") if closed == 0 => break,
            _ => {}
        }
    }
    names
}

/// The package or binary that the flag at `at` names, as `-p hub`, `--package=hub` or `--bin tool`.
/// The name is `None` when it is not a literal.
fn cargo_argument<'s>(tokens: &[Token<'s>], at: usize) -> Option<(&'static str, Option<&'s str>)> {
    let Token::Literal(flag) = tokens[at] else {
        return None;
    };
    let kind_of = |flag: &str| {
        if PACKAGE_FLAGS.contains(&flag) {
            Some("CargoPackage")
        } else {
            (flag == BIN_FLAG).then_some("CargoBin")
        }
    };
    if let Some((flag, name)) = flag.split_once('=') {
        let literal = !name.is_empty() && !name.contains('{');
        return Some((kind_of(flag)?, literal.then_some(name)));
    }
    let kind = kind_of(flag)?;
    let value = tokens[at + 1..]
        .iter()
        .find(|token| !matches!(token, Token::Text("," | ")" | "." | "arg" | "(" | "&")))?;
    match value {
        Token::Literal(name) => Some((kind, Some(name))),
        Token::Text(_) => Some((kind, None)),
    }
}

/// A path without the raw prefix of its segments. An identifier cannot hold `#`.
fn unraw_path(path: &str) -> String {
    path.replace("r#", "")
}

fn std_include_macro(path: &str) -> Option<&'static str> {
    let path = unraw_path(path);
    let path = path.trim_start_matches("::");
    let name = path
        .strip_prefix("std::")
        .or_else(|| path.strip_prefix("core::"))?;
    INCLUDE_MACROS
        .into_iter()
        .find(|candidate| *candidate == name)
}

pub fn rust_includes_of_source(source: &str) -> HashMap<String, String> {
    let mut parser = tree_sitter::Parser::new();
    let mut includes: HashMap<String, String> = HashMap::new();
    if parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .is_err()
    {
        return includes;
    }
    if let Some(tree) = parser.parse(source.as_bytes(), None) {
        let aliases = include_aliases(tree.root_node(), source.as_bytes());
        collect_includes(tree.root_node(), source.as_bytes(), &aliases, &mut includes);
    }
    includes
}

fn collect_includes(
    root: Node<'_>,
    source: &[u8],
    aliases: &HashMap<String, &'static str>,
    includes: &mut HashMap<String, String>,
) {
    let mut stack: Vec<(Node<'_>, Option<&str>, Option<&str>)> = vec![(root, None, None)];
    while let Some((node, macro_body, defined_body)) = stack.pop() {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        let mut body = macro_body;
        let mut defined = defined_body;
        let mut wrapped: Vec<(usize, &str)> = Vec::new();
        match node.kind() {
            "macro_definition" => {
                let name = node
                    .child_by_field_name("name")
                    .and_then(|n| text(n, source))
                    .map(unraw);
                body = name.or(macro_body);
                defined = name.or(defined_body);
            }
            "macro_invocation" => {
                if let (Some(name), Some(arguments)) = (
                    node.child_by_field_name("macro")
                        .and_then(|n| path_text(n, source)),
                    children.iter().find(|c| c.kind() == "token_tree"),
                ) {
                    record_call(&name, *arguments, source, macro_body, aliases, includes);
                    if defined_body != macro_body {
                        record_call(&name, *arguments, source, defined_body, aliases, includes);
                    }
                }
            }
            "token_tree" => {
                wrapped = wrapped_macro_bodies(&children, source);
                if hides_path(node, &children, source) {
                    includes.insert("Hidden:path".to_owned(), "path".to_owned());
                }
                let significant: Vec<Node<'_>> = children
                    .iter()
                    .copied()
                    .filter(|child| !child.kind().ends_with("comment"))
                    .collect();
                for window in significant.windows(3) {
                    if window[0].kind() == "identifier"
                        && window[1].kind() == "!"
                        && window[2].kind() == "token_tree"
                    {
                        if let Some(name) = text(window[0], source) {
                            record_call(name, window[2], source, macro_body, aliases, includes);
                            if defined_body != macro_body {
                                record_call(
                                    name,
                                    window[2],
                                    source,
                                    defined_body,
                                    aliases,
                                    includes,
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if (0..children.len()).any(|index| hides_module_path(&children, index, source)) {
            includes.insert("Hidden:path".to_owned(), "path".to_owned());
        }
        stack.extend(children.into_iter().enumerate().map(|(index, child)| {
            let child_body = wrapped
                .iter()
                .find(|(body_index, _)| *body_index == index)
                .map_or(body, |(_, name)| Some(*name));
            (child, child_body, defined)
        }));
    }
}

fn wrapped_macro_bodies<'s>(children: &[Node<'_>], source: &'s [u8]) -> Vec<(usize, &'s str)> {
    let significant: Vec<(usize, Node<'_>)> = children
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, child)| !child.kind().ends_with("comment"))
        .collect();
    significant
        .windows(4)
        .filter(|window| {
            text(window[0].1, source) == Some("macro_rules")
                && window[1].1.kind() == "!"
                && window[2].1.kind() == "identifier"
                && window[3].1.kind() == "token_tree"
        })
        .filter_map(|window| Some((window[3].0, text(window[2].1, source)?)))
        .collect()
}

/// Whether the tokens of a macro have a `path =` outside an attribute, a comment between the two
/// tokens, or an attribute of the form `#[$name = $value]` whose name is a fragment.
fn hides_path(node: Node<'_>, children: &[Node<'_>], source: &[u8]) -> bool {
    let tokens: Vec<Node<'_>> = children
        .iter()
        .copied()
        .filter(|child| !child.kind().ends_with("comment"))
        .collect();
    let named_path = tokens
        .windows(2)
        .any(|window| is_path_name(window[0], source) && window[1].kind() == "=");
    if named_path && !in_attribute(node) {
        return true;
    }
    // The cheap token test comes first: the ancestor walk is linear in the nesting depth.
    tokens
        .windows(2)
        .any(|window| window[0].kind() == "metavariable" && window[1].kind() == "=")
        && in_attribute_tokens(node)
}

/// Whether `node` is, or is below, the brackets of `#[...]` in the tokens of a macro.
fn in_attribute_tokens(node: Node<'_>) -> bool {
    std::iter::successors(Some(node), |parent| parent.parent())
        .take_while(|parent| parent.kind() == "token_tree")
        .any(|tree| {
            let mut before = previous_token(tree);
            if before.is_some_and(|b| b.kind() == "!") {
                before = before.and_then(previous_token);
            }
            tree.child(0).is_some_and(|open| open.kind() == "[")
                && before.is_some_and(|b| b.kind() == "#")
        })
}

/// The previous sibling that is not a comment.
fn previous_token(node: Node<'_>) -> Option<Node<'_>> {
    std::iter::successors(node.prev_sibling(), |before| before.prev_sibling())
        .find(|before| !before.kind().ends_with("comment"))
}

/// Whether a module has a `#[path]` that the module walk cannot follow.
///
/// The attributes are the siblings before the module, read from their tokens. A `cfg_attr` path on an inline module is not followed. A `#[path]` is followed for
/// `mod` items in the body, not for a `mod` that a macro call in the body declares. A `cfg_attr`
/// nested deeper than the reader follows hides the path of any module.
fn hides_module_path(siblings: &[Node<'_>], index: usize, source: &[u8]) -> bool {
    let module = siblings[index];
    if module.kind() != "mod_item" {
        return false;
    }
    let body = module.child_by_field_name("body");
    let mut cfg_attr_path = false;
    let mut path = false;
    for node in siblings[..index].iter().rev() {
        match node.kind() {
            "attribute_item" => match path_attribute(*node, source) {
                PathAttribute::TooDeep => return true,
                PathAttribute::CfgAttrPath => cfg_attr_path = true,
                PathAttribute::Path => path = true,
                PathAttribute::None => {}
            },
            kind if kind.ends_with("comment") => {}
            _ => break,
        }
    }
    body.is_some_and(|body| cfg_attr_path || (path && has_macro_call(body)))
}

fn has_macro_call(body: Node<'_>) -> bool {
    let mut stack = vec![body];
    while let Some(node) = stack.pop() {
        if node.kind() == "macro_invocation" {
            return true;
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    false
}

/// Whether `node` is below an attribute, as in `#[cfg_attr(test, path = "x.rs")]`.
fn in_attribute(node: Node<'_>) -> bool {
    std::iter::successors(node.parent(), |parent| parent.parent())
        .take_while(|parent| {
            parent.kind() != "macro_invocation" && parent.kind() != "macro_definition"
        })
        .any(|parent| parent.kind() == "attribute")
}

fn text<'s>(node: Node<'_>, source: &'s [u8]) -> Option<&'s str> {
    node.utf8_text(source).ok()
}

/// Whether a leaf token is the identifier `path`, also as `r#path`.
fn is_path_name(node: Node<'_>, source: &[u8]) -> bool {
    text(node, source).map(unraw) == Some("path")
}

fn record_call(
    name: &str,
    arguments: Node<'_>,
    source: &[u8],
    macro_body: Option<&str>,
    aliases: &HashMap<String, &'static str>,
    includes: &mut HashMap<String, String>,
) {
    let name = unraw_path(name);
    let name = name.as_str();
    let last = name.rsplit("::").next().unwrap_or(name).trim();
    if !INCLUDE_MACROS.contains(&last) {
        let key = match macro_body {
            Some(body) if body != last => Some(format!("Macro:{body}:Call:{last}")),
            Some(_) => None,
            None => Some(format!("Call:{last}")),
        };
        if let Some(key) = key {
            includes.insert(key, last.to_owned());
        }
    }
    let Some(macro_name) = aliases
        .get(name.trim())
        .copied()
        .or_else(|| INCLUDE_MACROS.into_iter().find(|m| *m == last))
    else {
        return;
    };
    let Some(raw) = text(arguments, source) else {
        return;
    };
    let (kind, path) = classify(raw);
    let key = match macro_body {
        Some(body) => format!("Macro:{body}:{kind}:{path}"),
        None => format!("{kind}:{path}"),
    };
    includes.insert(key, macro_name.to_owned());
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Literal(String),
    ManifestDir,
    OutDir,
    Unknown,
}

fn classify(raw: &str) -> (&'static str, String) {
    let inner = raw
        .get(1..raw.len().saturating_sub(1))
        .unwrap_or_default()
        .trim();
    let mut tokens = Tokens::new(inner);
    let Some(parts) = tokens.expression_list(0).filter(|_| tokens.at_end()) else {
        return ("Unresolved", inner.to_owned());
    };
    if parts.contains(&Part::OutDir) {
        return ("OutDir", String::new());
    }
    if parts.contains(&Part::Unknown) {
        return ("Unresolved", inner.to_owned());
    }
    let manifest = parts.first() == Some(&Part::ManifestDir);
    if parts[usize::from(manifest)..]
        .iter()
        .any(|part| !matches!(part, Part::Literal(_)))
    {
        return ("Unresolved", inner.to_owned());
    }
    let joined: String = parts
        .iter()
        .filter_map(|part| match part {
            Part::Literal(value) => Some(value.as_str()),
            _ => None,
        })
        .collect();
    if manifest {
        ("Manifest", joined.trim_start_matches('/').to_owned())
    } else {
        ("Relative", joined)
    }
}

struct Tokens {
    chars: Vec<char>,
    position: usize,
}

impl Tokens {
    fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            position: 0,
        }
    }

    fn next_is(&mut self, expected: char) -> bool {
        self.skip_space();
        self.chars.get(self.position) == Some(&expected)
    }

    /// Skips white space and comments, which rustc ignores between tokens.
    fn skip_space(&mut self) {
        loop {
            let here = self.chars.get(self.position).copied();
            let next = self.chars.get(self.position + 1).copied();
            match (here, next) {
                (Some(c), _) if c.is_whitespace() => self.position += 1,
                (Some('/'), Some('/')) => {
                    while self.chars.get(self.position).is_some_and(|c| *c != '\n') {
                        self.position += 1;
                    }
                }
                (Some('/'), Some('*')) => {
                    let mut depth = 0usize;
                    loop {
                        let pair = (
                            self.chars.get(self.position).copied(),
                            self.chars.get(self.position + 1).copied(),
                        );
                        match pair {
                            (None, _) => break,
                            (Some('/'), Some('*')) => {
                                depth += 1;
                                self.position += 2;
                            }
                            (Some('*'), Some('/')) => {
                                depth -= 1;
                                self.position += 2;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => self.position += 1,
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn at_end(&mut self) -> bool {
        self.skip_space();
        self.position >= self.chars.len()
    }

    fn eat(&mut self, expected: char) -> bool {
        self.skip_space();
        if self.chars.get(self.position) == Some(&expected) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn identifier(&mut self) -> Option<String> {
        self.skip_space();
        let start = self.position;
        while self
            .chars
            .get(self.position)
            .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            self.position += 1;
        }
        (self.position > start).then(|| self.chars[start..self.position].iter().collect())
    }

    fn string_literal(&mut self) -> Option<String> {
        self.skip_space();
        let start = self.position;
        let mut hashes = 0;
        let raw = self.chars.get(self.position) == Some(&'r');
        if raw {
            self.position += 1;
            while self.chars.get(self.position) == Some(&'#') {
                hashes += 1;
                self.position += 1;
            }
        }
        if self.chars.get(self.position) != Some(&'"') {
            self.position = start;
            return None;
        }
        self.position += 1;
        let body_start = self.position;
        loop {
            let c = *self.chars.get(self.position)?;
            if c == '\\' && !raw {
                self.position = start;
                return None;
            }
            if c == '"' {
                let closing = (1..=hashes).all(|n| self.chars.get(self.position + n) == Some(&'#'));
                if closing {
                    let body = self.chars[body_start..self.position].iter().collect();
                    self.position += 1 + hashes;
                    return Some(body);
                }
            }
            self.position += 1;
        }
    }

    fn expression_list(&mut self, depth: usize) -> Option<Vec<Part>> {
        let mut parts = Vec::new();
        loop {
            parts.extend(self.expression(depth)?);
            if !self.eat(',') || self.at_end() || self.next_is(')') {
                return Some(parts);
            }
        }
    }

    fn expression(&mut self, depth: usize) -> Option<Vec<Part>> {
        if depth > MAX_EXPRESSION_DEPTH {
            return None;
        }
        if let Some(literal) = self.string_literal() {
            return Some(vec![Part::Literal(literal)]);
        }
        let name = self.identifier()?;
        if !self.eat('!') || !self.eat('(') {
            return None;
        }
        let parts = match name.as_str() {
            "concat" if self.next_is(')') => Vec::new(),
            "concat" => self.expression_list(depth + 1)?,
            "env" => {
                let variable = self.string_literal()?;
                if self.eat(',') && !self.next_is(')') {
                    self.string_literal()?;
                    self.eat(',');
                }
                vec![match variable.as_str() {
                    "CARGO_MANIFEST_DIR" => Part::ManifestDir,
                    "OUT_DIR" => Part::OutDir,
                    _ => Part::Unknown,
                }]
            }
            _ => return None,
        };
        self.eat(')').then_some(parts)
    }
}
