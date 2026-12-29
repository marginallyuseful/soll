use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use soll_core::{
    category::Language, AnnotationKey, Diagnostic, DiagnosticBag, ErrorCode, Interner, TypeTag,
};
use soll_parser::rust::unraw;
use tree_sitter::Node;

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

pub const RUST_PATH_REFS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_refs", TypeTag::HashMapStringString);

pub const RUST_TREE_ITEMS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.tree_items", TypeTag::HashMapStringString);

pub const BIN_EXE_PREFIX: &str = "CARGO_BIN_EXE_";

const MAX_ITEM_ARGUMENT_LEVEL: usize = 8;

const MAX_ITEM_ARGUMENT_BYTES: usize = 262_144;

pub const MACRO_KIND_PREFIX: &str = "Macro";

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
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::Rust { tree } = &ctx.ast else {
            return CollectorOutput::default();
        };
        let mut refs: HashMap<String, String> = HashMap::new();
        let parser = RefCell::new(tree_sitter::Parser::new());
        let skipped = Cell::new(0usize);
        let walker = Walker {
            source: ctx.source.as_bytes(),
            in_macro_items: false,
            macro_level: 0,
            parser: &parser,
            skipped: &skipped,
        };
        walker.walk(tree.root_node(), 0, &mut refs);
        if skipped.get() > 0 {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::MacroArgumentSkipped,
                    format!(
                        "{} macro argument(s) above {MAX_ITEM_ARGUMENT_BYTES} bytes were not scanned for paths",
                        skipped.get()
                    ),
                )
                .with_file(ctx.path.as_str()),
            );
        }
        let mut output = CollectorOutput::default();
        if !refs.is_empty() {
            output.annotations.set_map(&RUST_PATH_REFS, &refs);
        }
        let items = tree_items(tree.root_node(), ctx.source.as_bytes());
        if !items.is_empty() {
            output.annotations.set_map(&RUST_TREE_ITEMS, &items);
        }
        output
    }
}

fn tree_items(root: Node<'_>, source: &[u8]) -> HashMap<String, String> {
    let mut items = HashMap::new();
    let mut stack = vec![(root, root.kind() == "source_file")];
    while let Some((node, in_scope)) = stack.pop() {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "mod_item" if child.child_by_field_name("body").is_none() => {
                    let name = child
                        .child_by_field_name("name")
                        .and_then(|n| n.utf8_text(source).ok())
                        .unwrap_or_default();
                    let key = if node.kind() == "source_file" {
                        "Mod"
                    } else {
                        "Nested"
                    };
                    items.insert(format!("{key}:{name}"), "Mod".to_owned());
                    continue;
                }
                "macro_invocation" | "expression_statement" if in_scope => {
                    let call = if child.kind() == "macro_invocation" {
                        Some(child)
                    } else {
                        child
                            .named_child(0)
                            .filter(|n| n.kind() == "macro_invocation")
                    };
                    if let Some(call) = call {
                        let name = call
                            .child_by_field_name("macro")
                            .and_then(|n| n.utf8_text(source).ok())
                            .unwrap_or_default();
                        let last = name.rsplit("::").next().unwrap_or(name).trim();
                        items.insert(format!("Item:{last}"), "Macro".to_owned());
                    }
                }
                "attribute_item" if in_scope => {
                    if let Ok(text) = child.utf8_text(source) {
                        let body = text.trim_start_matches('#').trim();
                        let body = body.strip_prefix('[').unwrap_or(body);
                        let body = body.strip_suffix(']').unwrap_or(body);
                        let mut names = Vec::new();
                        attribute_names(body, 0, &mut names);
                        for name in names {
                            items.insert(format!("Attr:{name}"), "Attr".to_owned());
                        }
                    }
                }
                _ => {}
            }
            let child_in_scope = child.kind() == "declaration_list" && node.kind() == "mod_item";
            stack.push((child, child_in_scope));
        }
    }
    items
}

const BUILTIN_ATTRIBUTES: &[&str] = &[
    "allow",
    "automatically_derived",
    "bench",
    "cfg",
    "cfg_attr",
    "cfg_eval",
    "coverage",
    "cold",
    "collapse_debuginfo",
    "debugger_visualizer",
    "deny",
    "deprecated",
    "derive",
    "doc",
    "expect",
    "export_name",
    "feature",
    "forbid",
    "global_allocator",
    "ignore",
    "inline",
    "instruction_set",
    "lang",
    "link",
    "link_name",
    "link_section",
    "macro_export",
    "macro_use",
    "may_dangle",
    "must_use",
    "naked",
    "no_builtins",
    "no_core",
    "no_implicit_prelude",
    "no_link",
    "no_main",
    "no_mangle",
    "no_std",
    "non_exhaustive",
    "optimize",
    "panic_handler",
    "path",
    "proc_macro",
    "proc_macro_attribute",
    "proc_macro_derive",
    "recursion_limit",
    "repr",
    "should_panic",
    "stable",
    "target_feature",
    "test",
    "thread_local",
    "track_caller",
    "type_length_limit",
    "unsafe",
    "unstable",
    "used",
    "warn",
    "windows_subsystem",
    "crate_name",
    "crate_type",
    "ffi_const",
];

const TOOL_PREFIXES: [&str; 6] = [
    "rustfmt::",
    "clippy::",
    "rustc_",
    "rust_analyzer::",
    "miri::",
    "diagnostic::",
];

const CFG_ATTR_DEPTH: usize = 8;

fn is_builtin_attribute(name: &str) -> bool {
    BUILTIN_ATTRIBUTES.contains(&name)
        || TOOL_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

fn attribute_names(body: &str, depth: usize, out: &mut Vec<String>) {
    let body = body.trim();
    let end = body
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '#')))
        .unwrap_or(body.len());
    // `r#` does not change the name of an attribute.
    let (name, rest) = (body[..end].replace("r#", ""), body[end..].trim_start());
    if name == "cfg_attr" {
        let arguments = rest
            .strip_prefix('(')
            .and_then(|inner| inner.rfind(')').map(|close| &inner[..close]))
            .filter(|_| depth < CFG_ATTR_DEPTH);
        if let Some(arguments) = arguments {
            for part in split_top_level(arguments).into_iter().skip(1) {
                attribute_names(part, depth + 1, out);
            }
            return;
        }
    } else if is_builtin_attribute(&name) {
        return;
    }
    out.push(name);
}

fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start, mut quoted, mut escaped) = (0usize, 0, false, false);
    for (index, c) in text.char_indices() {
        if quoted {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

struct Walker<'a> {
    source: &'a [u8],
    in_macro_items: bool,
    macro_level: usize,
    parser: &'a RefCell<tree_sitter::Parser>,
    skipped: &'a Cell<usize>,
}

struct Frame<'t> {
    node: Node<'t>,
    depth: usize,
    top_level: bool,
}

impl Walker<'_> {
    fn walk(&self, root: Node<'_>, depth: usize, refs: &mut HashMap<String, String>) {
        let mut stack = vec![Frame {
            node: root,
            depth,
            top_level: false,
        }];
        while let Some(Frame {
            node,
            depth,
            top_level,
        }) = stack.pop()
        {
            match node.kind() {
                "use_declaration" => {
                    self.record_use(node, depth, top_level, refs);
                    continue;
                }
                "scoped_identifier" | "scoped_type_identifier" => {
                    if let Some(segments) = self.segments(node) {
                        self.record(segments, depth, refs);
                    } else {
                        for rest in unresolved_path_rest(node) {
                            stack.push(Frame {
                                node: rest,
                                depth,
                                top_level: false,
                            });
                        }
                    }
                    continue;
                }
                "token_tree" => {
                    self.scan_token_tree(node, depth, refs);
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
            let child_top_level = node.kind() == "source_file" && !self.in_macro_items;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                stack.push(Frame {
                    node: child,
                    depth: child_depth,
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

    fn record_use(
        &self,
        node: Node<'_>,
        depth: usize,
        top_level: bool,
        refs: &mut HashMap<String, String>,
    ) {
        if let Some(argument) = node.child_by_field_name("argument") {
            let mut leaves = Vec::new();
            self.use_leaves(argument, &mut leaves);
            let rooted = self
                .text(argument)
                .is_some_and(|text| text.trim_start().starts_with("::"));
            for leaf in leaves {
                if rooted {
                    if !self.in_macro_items {
                        record_rooted(leaf, refs);
                    }
                    continue;
                }
                let is_root_item = leaf.len() == 2 && leaf[0] == "crate";
                if !top_level || is_root_item {
                    self.record(leaf, depth, refs);
                }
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
                    let Some(list) = node.child_by_field_name("list") else {
                        continue;
                    };
                    if let Some(path) = node.child_by_field_name("path") {
                        let Some(path) = self.segments(path) else {
                            continue;
                        };
                        prefix.extend(path);
                    }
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

    fn record(&self, segments: Vec<String>, depth: usize, refs: &mut HashMap<String, String>) {
        if !self.in_macro_items {
            record(segments, depth, refs);
            return;
        }
        let mut found = HashMap::new();
        record(segments, depth, &mut found);
        for (path, kind) in found {
            if kind != "ExternCrate" {
                refs.entry(path)
                    .or_insert_with(|| format!("{MACRO_KIND_PREFIX}{kind}"));
            }
        }
    }

    fn scan_item_arguments(
        &self,
        token_tree: Node<'_>,
        depth: usize,
        refs: &mut HashMap<String, String>,
    ) {
        let Some(text) = self.text(token_tree) else {
            return;
        };
        if self.macro_level >= MAX_ITEM_ARGUMENT_LEVEL {
            return;
        }
        let Some(inner) = text.get(1..text.len().saturating_sub(1)) else {
            return;
        };
        if !may_hold_item_paths(inner) {
            return;
        }
        if text.len() > MAX_ITEM_ARGUMENT_BYTES {
            self.skipped.set(self.skipped.get() + 1);
            return;
        }
        let tree = {
            let mut parser = self.parser.borrow_mut();
            if parser
                .set_language(&tree_sitter_rust::LANGUAGE.into())
                .is_err()
            {
                return;
            }
            let Some(tree) = parser.parse(inner, None) else {
                return;
            };
            tree
        };
        let root = tree.root_node();
        if !is_item_list(root) {
            return;
        }
        let nested = Walker {
            source: inner.as_bytes(),
            in_macro_items: true,
            macro_level: self.macro_level + 1,
            parser: self.parser,
            skipped: self.skipped,
        };
        nested.walk(root, depth, refs);
    }

    fn macro_name_of(&self, token_tree: Node<'_>) -> Option<&str> {
        let name = token_tree.parent()?.child_by_field_name("macro")?;
        self.text(name)?.rsplit("::").next().map(unraw)
    }

    fn scan_token_tree(&self, root: Node<'_>, depth: usize, refs: &mut HashMap<String, String>) {
        let quoted = self.macro_name_of(root).is_some_and(is_quoting_macro);
        let mut trees = vec![(root, 0usize, quoted)];
        let mut joined_trees: HashSet<usize> = HashSet::new();
        while let Some((node, level, quoted)) = trees.pop() {
            if node.kind() == "token_tree" && level < MAX_ITEM_ARGUMENT_LEVEL && !quoted {
                self.scan_item_arguments(node, depth, refs);
            }
            let mut cursor = node.walk();
            let mut last_ident: Option<&str> = None;
            let mut concat_bang = false;
            let mut quote_bang = false;
            let tokens: Vec<Node<'_>> = node
                .children(&mut cursor)
                .filter(|child| !is_comment(*child))
                .collect();
            for child in &tokens {
                match child.kind() {
                    "token_tree" => {
                        if concat_bang {
                            self.record_concat(*child, &mut joined_trees, refs);
                        }
                        trees.push((*child, level + 1, quoted || quote_bang));
                    }
                    "token_repetition" => trees.push((*child, level + 1, quoted)),
                    "string_literal" | "raw_string_literal" => self.record_bin_exe(*child, refs),
                    _ => {}
                }
                concat_bang = child.kind() == "!" && last_ident == Some("concat");
                quote_bang = child.kind() == "!" && last_ident.is_some_and(is_quoting_macro);
                last_ident = if child.kind() == "identifier" {
                    self.text(*child).map(unraw)
                } else {
                    None
                };
            }
            self.token_paths(&tokens, depth, refs);
        }
    }

    fn token_paths(&self, tokens: &[Node<'_>], depth: usize, refs: &mut HashMap<String, String>) {
        let mut index = 0;
        while index < tokens.len() {
            let starts_path =
                tokens[index].kind() == "identifier" && !is_blocked_path_start(tokens, index);
            if !starts_path {
                index += 1;
                continue;
            }
            let mut segments: Vec<String> = Vec::new();
            let mut end = index;
            loop {
                if let Some(text) = self.text(tokens[end]) {
                    segments.push(text.to_owned());
                }
                let continues = tokens.get(end + 1).is_some_and(|n| n.kind() == "::")
                    && tokens
                        .get(end + 2)
                        .is_some_and(|n| n.kind() == "identifier");
                if !continues {
                    break;
                }
                end += 2;
            }
            record(segments, depth, refs);
            index = end + 1;
        }
    }

    fn record_concat(
        &self,
        tree: Node<'_>,
        joined_trees: &mut HashSet<usize>,
        refs: &mut HashMap<String, String>,
    ) {
        if !joined_trees.contains(&tree.id()) {
            self.concat_value(tree, joined_trees, refs);
        }
    }

    fn concat_value(
        &self,
        tree: Node<'_>,
        joined_trees: &mut HashSet<usize>,
        refs: &mut HashMap<String, String>,
    ) -> Option<String> {
        joined_trees.insert(tree.id());
        let mut joined = String::new();
        let mut nested = 0;
        let mut nested_len = 0;
        let mut cursor = tree.walk();
        let children: Vec<Node<'_>> = tree.children(&mut cursor).collect();
        let mut index = 0;
        while index < children.len() {
            let child = children[index];
            index += 1;
            match child.kind() {
                "string_literal" | "raw_string_literal" => joined.push_str(self.literal(child)?),
                "(" | ")" | "[" | "]" | "{" | "}" | "," | "line_comment" | "block_comment" => {}
                "identifier" if self.text(child).map(unraw) == Some("concat") => {
                    children.get(index).filter(|node| node.kind() == "!")?;
                    let inner = children
                        .get(index + 1)
                        .filter(|node| node.kind() == "token_tree")?;
                    let value = self.concat_value(*inner, joined_trees, refs)?;
                    nested += 1;
                    nested_len = value.len();
                    if joined.is_empty() {
                        joined = value;
                    } else {
                        joined.push_str(&value);
                    }
                    index += 2;
                }
                _ => return None,
            }
        }
        let repeats_nested = nested == 1 && joined.len() == nested_len;
        if !repeats_nested {
            self.record_bin_exe_name(&joined, refs);
        }
        Some(joined)
    }

    fn literal(&self, node: Node<'_>) -> Option<&str> {
        let text = self.text(node)?;
        Some(
            text.trim_start_matches('r')
                .trim_matches('#')
                .trim_matches('"'),
        )
    }

    fn record_bin_exe(&self, node: Node<'_>, refs: &mut HashMap<String, String>) {
        if let Some(literal) = self.literal(node) {
            self.record_bin_exe_name(literal, refs);
        }
    }

    fn record_bin_exe_name(&self, literal: &str, refs: &mut HashMap<String, String>) {
        let is_binary = literal
            .strip_prefix(BIN_EXE_PREFIX)
            .is_some_and(|name| !name.is_empty() && !name.contains(char::is_whitespace));
        if is_binary && !refs.contains_key(literal) {
            refs.insert(literal.to_owned(), BIN_EXE_KIND.to_owned());
        }
    }
}

fn is_comment(node: Node<'_>) -> bool {
    matches!(node.kind(), "line_comment" | "block_comment")
}

fn is_blocked_path_start(tokens: &[Node<'_>], index: usize) -> bool {
    let Some(before) = index.checked_sub(1).map(|i| tokens[i].kind()) else {
        return false;
    };
    match before {
        "." | "$" | "metavariable" => true,
        "::" => index
            .checked_sub(2)
            .is_some_and(|i| is_path_segment_end(tokens[i].kind())),
        _ => false,
    }
}

fn is_path_segment_end(kind: &str) -> bool {
    matches!(
        kind,
        "identifier" | "crate" | "self" | "super" | "metavariable" | ">"
    )
}

fn is_quoting_macro(name: &str) -> bool {
    matches!(
        name,
        "quote" | "quote_spanned" | "stringify" | "parse_quote" | "parse_quote_spanned"
    )
}

fn may_hold_item_paths(text: &str) -> bool {
    if !text.contains("::") {
        return false;
    }
    let mut rest = text.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("//") {
            rest = after
                .split_once('\n')
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after
                .split_once("*/")
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else {
            break;
        }
    }
    if rest.starts_with('#') {
        return true;
    }
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    matches!(
        &rest[..end],
        "use" | "pub" | "mod" | "fn" | "impl" | "unsafe" | "async" | "extern" | "const"
    )
}

fn is_item_list(root: Node<'_>) -> bool {
    if root.has_error() || root.named_child_count() == 0 {
        return false;
    }
    let mut cursor = root.walk();
    let mut kinds = root.named_children(&mut cursor).map(|child| child.kind());
    kinds.all(|kind| {
        matches!(
            kind,
            "use_declaration"
                | "mod_item"
                | "function_item"
                | "impl_item"
                | "attribute_item"
                | "line_comment"
                | "block_comment"
        )
    })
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

fn record_rooted(segments: Vec<String>, refs: &mut HashMap<String, String>) {
    let Some(first) = segments.first() else {
        return;
    };
    if first.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && !NOT_A_CRATE.contains(&unraw(first))
        && !matches!(first.as_str(), "crate" | "self" | "super")
    {
        refs.insert(segments.join("::"), "ExternCrate".to_owned());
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
                || NOT_A_CRATE.contains(&unraw(first))
            {
                return;
            }
            "ExternCrate"
        }
    };
    refs.insert(segments.join("::"), kind.to_owned());
}
