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
/// `Relative` (a path relative to the directory of the file), `Manifest` (a path
/// below `CARGO_MANIFEST_DIR`), `OutDir` (a path below `OUT_DIR`) or `Unresolved`
/// (any other argument, kept as its source text).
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
        collect_includes(tree.root_node(), ctx.source.as_bytes(), &mut includes);
        let mut output = CollectorOutput::default();
        if !includes.is_empty() {
            output.annotations.set_map(&RUST_INCLUDES, &includes);
        }
        output
    }
}

fn collect_includes(root: Node<'_>, source: &[u8], includes: &mut HashMap<String, String>) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        match node.kind() {
            "macro_invocation" => {
                if let (Some(name), Some(arguments)) = (
                    node.child_by_field_name("macro")
                        .and_then(|n| text(n, source)),
                    children.iter().find(|c| c.kind() == "token_tree"),
                ) {
                    record_call(name, *arguments, source, includes);
                }
            }
            "token_tree" => {
                for window in children.windows(3) {
                    if window[0].kind() == "identifier"
                        && window[1].kind() == "!"
                        && window[2].kind() == "token_tree"
                    {
                        if let Some(name) = text(window[0], source) {
                            record_call(name, window[2], source, includes);
                        }
                    }
                }
            }
            _ => {}
        }
        stack.extend(children);
    }
}

fn text<'s>(node: Node<'_>, source: &'s [u8]) -> Option<&'s str> {
    node.utf8_text(source).ok()
}

fn record_call(
    name: &str,
    arguments: Node<'_>,
    source: &[u8],
    includes: &mut HashMap<String, String>,
) {
    let macro_name = name.rsplit("::").next().unwrap_or(name).trim();
    if !INCLUDE_MACROS.contains(&macro_name) {
        return;
    }
    let Some(raw) = text(arguments, source) else {
        return;
    };
    let (kind, path) = classify(raw);
    includes.insert(format!("{kind}:{path}"), macro_name.to_owned());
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
    if parts.contains(&Part::Unknown) {
        return ("Unresolved", inner.to_owned());
    }
    if parts.contains(&Part::OutDir) {
        return ("OutDir", String::new());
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
                    "OUT_DIR" => Part::OutDir,
                    _ => Part::Unknown,
                }]
            }
            _ => return None,
        };
        self.eat(')').then_some(parts)
    }
}
