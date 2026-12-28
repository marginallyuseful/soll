//! `RustIncludeCollector` records the files that a Rust file pulls in with `include!`, `include_str!` and `include_bytes!`.

use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};
use tree_sitter::Node;

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Annotation key of the include references of a file.
///
/// Each key is `<kind>:<path>` and each value is the macro name. The kind is
/// `Relative` (a path relative to the directory of the file, also the literal
/// of a `#[path = "..."]` in the tokens of a macro call or a `macro_rules!` body), `Manifest` (a path
/// below `CARGO_MANIFEST_DIR`), `OutDir` (an argument that names `OUT_DIR`) or `Unresolved`
/// (any other argument, kept as its source text). An include in a `macro_rules!`
/// body has the key `Macro:<macro>:<kind>:<path>`, a call of another macro in a
/// `macro_rules!` body has the key `Macro:<macro>:Call:<called>`, and each other
/// macro call of the file has the key `Call:<macro>`. A call of an include alias
/// has the include key and the call key of the alias name.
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
                        .and_then(|n| text(n, source)),
                    node.child_by_field_name("alias")
                        .and_then(|n| text(n, source)),
                ) {
                    if let Some(name) = std_include_macro(&format!("{prefix}{path}")) {
                        aliases.insert(alias.to_owned(), name);
                    }
                }
            }
            "scoped_use_list" => {
                let path = node
                    .child_by_field_name("path")
                    .and_then(|n| text(n, source))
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

fn std_include_macro(path: &str) -> Option<&'static str> {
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
                    .and_then(|n| text(n, source));
                body = name.or(macro_body);
                defined = name.or(defined_body);
            }
            "macro_invocation" => {
                if let (Some(name), Some(arguments)) = (
                    node.child_by_field_name("macro")
                        .and_then(|n| text(n, source)),
                    children.iter().find(|c| c.kind() == "token_tree"),
                ) {
                    record_call(name, *arguments, source, macro_body, aliases, includes);
                    if defined_body != macro_body {
                        record_call(name, *arguments, source, defined_body, aliases, includes);
                    }
                }
            }
            "token_tree" => {
                wrapped = wrapped_macro_bodies(&children, source);
                for window in children.windows(3) {
                    if text(window[0], source) == Some("path") && window[1].kind() == "=" {
                        if let Some(path) = literal_value(window[2], source) {
                            let key = match macro_body {
                                Some(body) => format!("Macro:{body}:Relative:{path}"),
                                None => format!("Relative:{path}"),
                            };
                            includes.insert(key, "path".to_owned());
                        }
                    }
                }
                for window in children.windows(3) {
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
    children
        .windows(4)
        .enumerate()
        .filter(|(_, window)| {
            text(window[0], source) == Some("macro_rules")
                && window[1].kind() == "!"
                && window[2].kind() == "identifier"
                && window[3].kind() == "token_tree"
        })
        .filter_map(|(index, window)| Some((index + 3, text(window[2], source)?)))
        .collect()
}

/// The value of a plain or raw string literal, or `None` for any other token.
fn literal_value(node: Node<'_>, source: &[u8]) -> Option<String> {
    let raw = text(node, source)?;
    match node.kind() {
        "string_literal" => Some(raw.strip_prefix('"')?.strip_suffix('"')?.to_owned()),
        "raw_string_literal" => {
            let rest = raw.strip_prefix('r')?;
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            let inner = rest[hashes..].strip_prefix('"')?;
            Some(
                inner
                    .strip_suffix(&"#".repeat(hashes))?
                    .strip_suffix('"')?
                    .to_owned(),
            )
        }
        _ => None,
    }
}

fn text<'s>(node: Node<'_>, source: &'s [u8]) -> Option<&'s str> {
    node.utf8_text(source).ok()
}

fn record_call(
    name: &str,
    arguments: Node<'_>,
    source: &[u8],
    macro_body: Option<&str>,
    aliases: &HashMap<String, &'static str>,
    includes: &mut HashMap<String, String>,
) {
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
    Unknown,
}

fn classify(raw: &str) -> (&'static str, String) {
    let inner = raw
        .get(1..raw.len().saturating_sub(1))
        .unwrap_or_default()
        .trim();
    if inner.contains("\"OUT_DIR\"") {
        return ("OutDir", String::new());
    }
    let mut tokens = Tokens::new(inner);
    let Some(parts) = tokens.expression_list(0).filter(|_| tokens.at_end()) else {
        return ("Unresolved", inner.to_owned());
    };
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

    fn skip_space(&mut self) {
        while self
            .chars
            .get(self.position)
            .is_some_and(|c| c.is_whitespace())
        {
            self.position += 1;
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
                    _ => Part::Unknown,
                }]
            }
            _ => return None,
        };
        self.eat(')').then_some(parts)
    }
}
