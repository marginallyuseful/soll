//! `RustPathRefCollector` records the paths that a Rust file names without a top-level `use`.

use std::collections::HashMap;
use std::rc::Rc;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};
use tree_sitter::Node;

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Annotation key of the Rust path references of a file.
///
/// The value maps each full path (`crate::a::f`, `basec::util::f`) to its kind
/// (`CrateRelative`, `SuperRelative`, `SelfRelative`, `ExternCrate`). A string literal
/// `CARGO_BIN_EXE_<name>` adds the entry `CARGO_BIN_EXE_<name>` of kind `BinExe`. A `super::`
/// prefix counts from the module of the file, so a path in an inline module drops
/// the steps that stay inside the file.
pub const RUST_PATH_REFS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_refs", TypeTag::HashMapStringString);

/// Prefix of the environment variable that Cargo sets for each binary of a package.
pub const BIN_EXE_PREFIX: &str = "CARGO_BIN_EXE_";

/// Kind of a reference to a binary target through `CARGO_BIN_EXE_<name>`.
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

/// Records the paths that a Rust file names without a top-level `use`.
///
/// Paths of the standard library, of primitive types and of local types add no
/// entry. A path of an unknown crate adds an entry that the graph reducer drops,
/// because only the graph knows the crates of the workspace.
#[derive(Debug, Default)]
pub struct RustPathRefCollector;

impl RustPathRefCollector {
    /// Creates a new `RustPathRefCollector`.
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
    modules: Rc<Vec<String>>,
    in_attribute: bool,
}

impl Walker<'_> {
    fn walk(&self, root: Node<'_>, refs: &mut HashMap<String, String>) {
        let mut stack = vec![Frame {
            node: root,
            modules: Rc::new(Vec::new()),
            in_attribute: false,
        }];
        while let Some(Frame {
            node,
            mut modules,
            in_attribute,
        }) = stack.pop()
        {
            let depth = modules.len();
            match node.kind() {
                "use_declaration" => {
                    if node.parent().is_some_and(|p| p.kind() != "source_file") {
                        self.record_use(node, depth, refs);
                    }
                    continue;
                }
                "scoped_identifier" | "scoped_type_identifier" => {
                    if let Some(segments) = self.segments(node) {
                        record(segments, depth, refs);
                        continue;
                    }
                }
                "token_tree" => {
                    self.scan_token_tree(node, depth, in_attribute, refs);
                    continue;
                }
                "string_literal" | "raw_string_literal" => {
                    self.record_bin_exe(node, refs);
                    continue;
                }
                "mod_item" => {
                    let Some(name) = node
                        .child_by_field_name("name")
                        .and_then(|name| self.text(name))
                    else {
                        continue;
                    };
                    if node.child_by_field_name("body").is_none() {
                        record_module_file(&modules, name, refs);
                        continue;
                    }
                    let mut inner = modules.as_ref().clone();
                    inner.push(name.to_owned());
                    modules = Rc::new(inner);
                }
                _ => {}
            }
            let child_in_attribute =
                in_attribute || matches!(node.kind(), "attribute_item" | "inner_attribute_item");
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                stack.push(Frame {
                    node: child,
                    modules: Rc::clone(&modules),
                    in_attribute: child_in_attribute,
                });
            }
        }
    }

    fn text(&self, node: Node<'_>) -> Option<&str> {
        node.utf8_text(self.source).ok()
    }

    fn segments(&self, node: Node<'_>) -> Option<Vec<String>> {
        match node.kind() {
            "identifier" | "type_identifier" | "crate" | "self" | "super" => {
                Some(vec![self.text(node)?.to_owned()])
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                let mut segments = match node.child_by_field_name("path") {
                    Some(path) => self.segments(path)?,
                    None => Vec::new(),
                };
                segments.push(self.text(node.child_by_field_name("name")?)?.to_owned());
                Some(segments)
            }
            _ => None,
        }
    }

    fn record_use(&self, node: Node<'_>, depth: usize, refs: &mut HashMap<String, String>) {
        if let Some(argument) = node.child_by_field_name("argument") {
            let mut leaves = Vec::new();
            self.use_leaves(argument, &[], &mut leaves);
            for leaf in leaves {
                record(leaf, depth, refs);
            }
        }
    }

    fn use_leaves(&self, node: Node<'_>, prefix: &[String], out: &mut Vec<Vec<String>>) {
        match node.kind() {
            "scoped_use_list" => {
                let Some(path) = node
                    .child_by_field_name("path")
                    .and_then(|n| self.segments(n))
                else {
                    return;
                };
                let Some(list) = node.child_by_field_name("list") else {
                    return;
                };
                let joined = [prefix, &path].concat();
                self.use_leaves(list, &joined, out);
            }
            "use_list" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.use_leaves(child, prefix, out);
                }
            }
            "use_as_clause" => {
                if let Some(path) = node.child_by_field_name("path") {
                    self.use_leaves(path, prefix, out);
                }
            }
            "use_wildcard" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.use_leaves(child, prefix, out);
                }
            }
            "self" => out.push(prefix.to_vec()),
            _ => {
                if let Some(segments) = self.segments(node) {
                    out.push([prefix, &segments].concat());
                }
            }
        }
    }

    fn scan_token_tree(
        &self,
        node: Node<'_>,
        depth: usize,
        in_attribute: bool,
        refs: &mut HashMap<String, String>,
    ) {
        let mut current: Vec<String> = Vec::new();
        let mut after_separator = false;
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for child in children {
            let segment = match child.kind() {
                "identifier" | "crate" | "self" | "super" => self.text(child).map(str::to_owned),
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
                "token_tree" => self.scan_token_tree(child, depth, in_attribute, refs),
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

fn record_module_file(modules: &[String], name: &str, refs: &mut HashMap<String, String>) {
    if modules.is_empty() {
        return;
    }
    let path = ["self"]
        .into_iter()
        .chain(modules.iter().map(String::as_str))
        .chain([name])
        .collect::<Vec<_>>()
        .join("::");
    refs.insert(path, "SelfRelative".to_owned());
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
