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
