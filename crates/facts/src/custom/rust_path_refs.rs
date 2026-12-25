use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};
use tree_sitter::Node;

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

pub const RUST_PATH_REFS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_refs", TypeTag::HashMapStringString);

pub const BIN_EXE_PREFIX: &str = "CARGO_BIN_EXE_";

pub const BIN_EXE_KIND: &str = "BinExe";

static RUST_LANGUAGES: &[Language] = &[Language::Rust];

const NOT_A_CRATE: [&str; 22] = [
    "std",
    "core",
    "alloc",
    "proc_macro",
    "test",
    "bool",
    "char",
    "str",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "f32",
    "f64",
];

#[derive(Debug, Default)]
pub struct RustPathRefCollector;

impl RustPathRefCollector {
    pub fn new() -> Self {
        Self
    }
}

impl FactCollector for RustPathRefCollector {
    fn name(&self) -> &str {
        "RustPathRef"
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
        let mut refs: HashMap<String, String> = HashMap::new();
        let walker = Walker {
            source: ctx.source.as_bytes(),
        };
        walker.walk(tree.root_node(), &mut refs);
        let mut output = CollectorOutput::default();
        if !refs.is_empty() {
            output.annotations.set_map(&RUST_PATH_REFS, &refs);
        }
        output
    }
}

struct Walker<'a> {
    source: &'a [u8],
}

struct Frame<'t> {
    node: Node<'t>,
    depth: usize,
    in_attribute: bool,
    top_level: bool,
}

impl Walker<'_> {
    fn walk(&self, root: Node<'_>, refs: &mut HashMap<String, String>) {
        let mut stack = vec![Frame {
            node: root,
            depth: 0,
            in_attribute: false,
            top_level: false,
        }];
        while let Some(Frame {
            node,
            depth,
            in_attribute,
            top_level,
        }) = stack.pop()
        {
            match node.kind() {
                "use_declaration" => {
                    if !top_level {
                        self.record_use(node, depth, refs);
                    }
                    continue;
                }
                "scoped_identifier" | "scoped_type_identifier" => {
                    if let Some(segments) = self.segments(node) {
                        record(segments, depth, refs);
                    } else {
                        for rest in unresolved_path_rest(node) {
                            stack.push(Frame {
                                node: rest,
                                depth,
                                in_attribute,
                                top_level: false,
                            });
                        }
                    }
                    continue;
                }
                "token_tree" => {
                    self.scan_token_tree(node, depth, in_attribute, refs);
                    continue;
                }
                "string_literal" | "raw_string_literal" => {
                    self.record_bin_exe(node, refs);
                    continue;
                }
                _ => {}
            }
            let child_depth = if node.kind() == "mod_item" {
                depth + 1
            } else {
                depth
            };
            let child_in_attribute =
                in_attribute || matches!(node.kind(), "attribute_item" | "inner_attribute_item");
            let child_top_level = node.kind() == "source_file";
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                stack.push(Frame {
                    node: child,
                    depth: child_depth,
                    in_attribute: child_in_attribute,
                    top_level: child_top_level,
                });
            }
        }
    }

    fn text(&self, node: Node<'_>) -> Option<&str> {
        node.utf8_text(self.source).ok()
    }

    fn segments(&self, node: Node<'_>) -> Option<Vec<String>> {
        let mut names = Vec::new();
        let mut current = node;
        while matches!(
            current.kind(),
            "scoped_identifier" | "scoped_type_identifier"
        ) {
            names.push(self.text(current.child_by_field_name("name")?)?);
            match current.child_by_field_name("path") {
                Some(path) => current = path,
                None => {
                    names.reverse();
                    return Some(names.into_iter().map(str::to_owned).collect());
                }
            }
        }
        if !matches!(
            current.kind(),
            "identifier" | "type_identifier" | "crate" | "self" | "super"
        ) {
            return None;
        }
        names.push(self.text(current)?);
        names.reverse();
        Some(names.into_iter().map(str::to_owned).collect())
    }

    fn record_use(&self, node: Node<'_>, depth: usize, refs: &mut HashMap<String, String>) {
        if let Some(argument) = node.child_by_field_name("argument") {
            let mut leaves = Vec::new();
            self.use_leaves(argument, &mut leaves);
            for leaf in leaves {
                record(leaf, depth, refs);
            }
        }
    }

    fn use_leaves(&self, root: Node<'_>, out: &mut Vec<Vec<String>>) {
        let mut prefix: Vec<String> = Vec::new();
        let mut stack = vec![(root, 0usize)];
        while let Some((node, prefix_len)) = stack.pop() {
            prefix.truncate(prefix_len);
            match node.kind() {
                "scoped_use_list" => {
                    let Some(path) = node
                        .child_by_field_name("path")
                        .and_then(|n| self.segments(n))
                    else {
                        continue;
                    };
                    let Some(list) = node.child_by_field_name("list") else {
                        continue;
                    };
                    prefix.extend(path);
                    stack.push((list, prefix.len()));
                }
                "use_list" | "use_wildcard" => {
                    let mut cursor = node.walk();
                    for child in node.named_children(&mut cursor) {
                        stack.push((child, prefix_len));
                    }
                }
                "use_as_clause" => {
                    if let Some(path) = node.child_by_field_name("path") {
                        stack.push((path, prefix_len));
                    }
                }
                "self" => out.push(prefix.clone()),
                _ => {
                    if let Some(segments) = self.segments(node) {
                        out.push([prefix.as_slice(), &segments].concat());
                    }
                }
            }
        }
    }

    fn scan_token_tree(
        &self,
        root: Node<'_>,
        depth: usize,
        in_attribute: bool,
        refs: &mut HashMap<String, String>,
    ) {
        let mut trees = vec![root];
        while let Some(node) = trees.pop() {
            let mut current: Vec<String> = Vec::new();
            let mut after_separator = false;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                let segment = match child.kind() {
                    "identifier" | "crate" | "self" | "super" => {
                        self.text(child).map(str::to_owned)
                    }
                    "metavariable" => self
                        .text(child)
                        .filter(|text| *text == "$crate")
                        .map(|_| "crate".to_owned()),
                    _ => None,
                };
                if let Some(segment) = segment {
                    if !current.is_empty() && !after_separator {
                        record(std::mem::take(&mut current), depth, refs);
                    }
                    current.push(segment);
                    after_separator = false;
                    continue;
                }
                if child.kind() == "::" && !current.is_empty() {
                    after_separator = true;
                    continue;
                }
                record(std::mem::take(&mut current), depth, refs);
                after_separator = false;
                match child.kind() {
                    "token_tree" => trees.push(child),
                    "string_literal" | "raw_string_literal" => {
                        self.record_bin_exe(child, refs);
                        if in_attribute {
                            self.record_string_path(child, depth, refs);
                        }
                    }
                    _ => {}
                }
            }
            record(current, depth, refs);
        }
    }

    fn record_bin_exe(&self, node: Node<'_>, refs: &mut HashMap<String, String>) {
        let Some(text) = self.text(node) else {
            return;
        };
        let literal = text
            .trim_start_matches('r')
            .trim_matches('#')
            .trim_matches('"');
        let is_binary = literal
            .strip_prefix(BIN_EXE_PREFIX)
            .is_some_and(|name| !name.is_empty() && !name.contains(char::is_whitespace));
        if is_binary {
            refs.insert(literal.to_owned(), BIN_EXE_KIND.to_owned());
        }
    }

    fn record_string_path(&self, node: Node<'_>, depth: usize, refs: &mut HashMap<String, String>) {
        let Some(text) = self.text(node) else {
            return;
        };
        let inner = text.trim_matches('"');
        let segments: Vec<&str> = inner.split("::").collect();
        let is_path = segments.len() >= 2
            && segments.iter().all(|segment| {
                !segment.is_empty()
                    && segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !segment.starts_with(|c: char| c.is_ascii_digit())
            });
        if is_path {
            record(
                segments.iter().map(|s| (*s).to_owned()).collect(),
                depth,
                refs,
            );
        }
    }
}

fn is_scoped_path(node: Node<'_>) -> bool {
    matches!(node.kind(), "scoped_identifier" | "scoped_type_identifier")
}

fn unresolved_path_rest(node: Node<'_>) -> Vec<Node<'_>> {
    let mut current = node;
    loop {
        let path = current.child_by_field_name("path");
        match path {
            Some(path) if current.child_by_field_name("name").is_some() => {
                if is_scoped_path(path) {
                    current = path;
                } else {
                    return vec![path];
                }
            }
            _ => {
                let mut cursor = current.walk();
                return current.children(&mut cursor).collect();
            }
        }
    }
}

fn record(mut segments: Vec<String>, depth: usize, refs: &mut HashMap<String, String>) {
    if segments.len() < 2 {
        return;
    }
    let kind = match segments[0].as_str() {
        "crate" => "CrateRelative",
        "self" => {
            if depth > 0 {
                return;
            }
            "SelfRelative"
        }
        "super" => {
            let steps = segments.iter().take_while(|s| *s == "super").count();
            if steps <= depth || steps == segments.len() {
                return;
            }
            segments.drain(..depth);
            "SuperRelative"
        }
        first => {
            if !first.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                || NOT_A_CRATE.contains(&first)
            {
                return;
            }
            "ExternCrate"
        }
    };
    refs.insert(segments.join("::"), kind.to_owned());
}
