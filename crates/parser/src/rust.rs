//! Rust source file parser using tree-sitter-rust.
//!
//! `RustParser` implements [`LanguageParser`] for `.rs` files. It uses the
//! tree-sitter Rust grammar to extract declarations from each file, producing a
//! [`ParsedFile`] that feeds into the graph-construction pipeline.
//!
//! The parser handles three categories of declarations:
//!
//! 1. **`use` declarations** — represented as [`ImportRecord`] entries. Each
//!    specifier has its leading `crate::`, `super::`, or `self::` prefix stripped,
//!    and the kind is stored in the `"rust.kind"` annotation. A glob use keeps a
//!    `::*` suffix (`use crate::x::*` has the specifier `"x::*"`). Nested use trees
//!    (`use std::{a, b}`) are recursively flattened. `pub use` additionally
//!    produces [`ExportRecord`] entries with the appropriate [`ExportKind`].
//!
//! 2. **`mod foo;` declarations** — file-based module inclusions emitted as
//!    [`ImportRecord`] with `is_side_effect = true` and kind `"ModDeclaration"`.
//!    A `mod bar;` inside an inline `mod foo { ... }` block has the specifier
//!    `"mod foo::bar"`, a key that no `use` path can produce. `pub mod` additionally
//!    produces an [`ExportRecord`] with [`ExportKind::Named`].
//!
//! 3. **`extern crate` declarations** — emitted as [`ImportRecord`] with kind
//!    `"ExternCrateDecl"`. Aliased form (`extern crate foo as bar`) stores the
//!    alias in `namespace`.
//!
//! Additionally, for each `use_declaration` and `mod_item`, the parser inspects
//! preceding `attribute_item` siblings to populate:
//!
//! - **`rust.cfg`** — maps each specifier to its `#[cfg(...)]` condition string.
//! - **`rust.path_override`** — maps each mod specifier that has a `#[path = "..."]`
//!   attribute to one entry for each `mod` declaration of that name, in source
//!   order: the attribute value, or an empty string for a declaration without
//!   the attribute. A `#[cfg_attr(<cfg>, path = "...")]` attribute gives an
//!   empty string followed by its path values, because the parser does not
//!   evaluate the cfg.
//! - **`rust.visibility`** — maps each specifier to its visibility modifier text
//!   (`"pub"`, `"pub(crate)"`, `"pub(super)"`, etc.).

use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::Language;
use soll_core::path::RootRelativePath;
use soll_core::{Annotations, DiagnosticBag, FileId, Interner, ModuleSpecifier, Span, SymbolId};

use crate::traits::LanguageParser;
use crate::types::{
    ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile,
};

/// The languages handled by `RustParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Typed annotation key for Rust import kind classification.
///
/// The value is a `HashMap<String, String>` mapping each specifier string to
/// a kind string. Valid kind strings are defined by [`RustKind`]. Exported so
/// downstream crates (e.g. facts collectors, graph reducers) can read this
/// annotation from parsed file facts.
pub const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

/// Typed annotation key for Rust cfg conditions.
///
/// The value is a `HashMap<String, String>` mapping each specifier string to the
/// cfg condition string extracted from the `#[cfg(...)]` attribute immediately
/// preceding the `use_declaration` or `mod_item` that produced the specifier. For
/// example, `#[cfg(test)] mod tests;` stores `"tests" -> "test"`. Exported so
/// downstream crates can read this annotation from parsed file facts.
pub const RUST_CFG: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.cfg", TypeTag::HashMapStringString);

pub const RUST_KIND_ALSO: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.kind_also", TypeTag::HashMapStringVecString);

/// Typed annotation key for Rust path overrides.
///
/// The value is a `HashMap<String, Vec<String>>` mapping each mod-specifier string
/// to one entry for each `mod` declaration of that name, in source order. An entry
/// is the path string from a `#[path = "..."]` attribute, or an empty string for a
/// declaration without the attribute. For example, `#[path = "custom.rs"] mod foo;`
/// stores `"foo" -> ["custom.rs"]`, and `mod foo;` followed by
/// `#[path = "custom.rs"] mod foo;` stores `"foo" -> ["", "custom.rs"]`. A name
/// without any `#[path]` attribute does not appear. Only `mod_item` nodes can carry
/// `#[path]`; `use_declaration` nodes do not. Exported so downstream crates can
/// read this annotation from parsed file facts.
pub const RUST_PATH_OVERRIDE: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.path_override", TypeTag::HashMapStringVecString);

/// Typed annotation key for Rust visibility modifiers.
///
/// The value is a `HashMap<String, String>` mapping each specifier string to the
/// full text of its visibility modifier (`"pub"`, `"pub(crate)"`, `"pub(super)"`,
/// etc.). Items without an explicit visibility modifier do not appear in this map.
/// Exported so downstream crates can read this annotation from parsed file facts.
pub const RUST_VISIBILITY: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.visibility", TypeTag::HashMapStringString);

/// Classifies the origin of a Rust import record.
///
/// Used to populate the `"rust.kind"` annotation on [`ParsedFile`] so that the
/// resolver and downstream tools can apply the correct module resolution
/// strategy for each import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RustKind {
    /// Path starts with `crate::` (e.g. `use crate::foo::Bar`).
    CrateRelative,
    /// Path starts with `super::` (e.g. `use super::util`).
    SuperRelative,
    /// Path starts with `self::` (e.g. `use self::helper`).
    SelfRelative,
    /// Path is a bare external crate reference (e.g. `use serde::Serialize`).
    ExternCrate,
    /// A file-based `mod foo;` declaration that includes a sibling source file.
    ModDeclaration,
    /// An `extern crate` declaration that links a crate by name.
    ExternCrateDecl,
}

impl RustKind {
    /// Returns the canonical string form stored in the `"rust.kind"` annotation.
    fn as_str(self) -> &'static str {
        match self {
            RustKind::CrateRelative => "CrateRelative",
            RustKind::SuperRelative => "SuperRelative",
            RustKind::SelfRelative => "SelfRelative",
            RustKind::ExternCrate => "ExternCrate",
            RustKind::ModDeclaration => "ModDeclaration",
            RustKind::ExternCrateDecl => "ExternCrateDecl",
        }
    }
}

/// The built-in Rust parser.
///
/// Uses tree-sitter-rust to parse `.rs` source files. For each file it
/// extracts:
/// - All `use` declarations (including nested use trees and wildcards) as
///   [`ImportRecord`] entries. Nested trees are recursively flattened — for
///   example `use std::{collections::HashMap, io::Write}` yields two records.
///   The specifier is the full use path with any leading `crate::`, `super::`,
///   or `self::` prefix stripped. `pub use` additionally emits [`ExportRecord`]
///   entries.
/// - File-based `mod foo;` declarations (no inline body) as [`ImportRecord`]
///   entries with `is_side_effect = true`. `pub mod` additionally emits an
///   [`ExportRecord`] with [`ExportKind::Named`].
/// - `extern crate` declarations as [`ImportRecord`] entries with kind
///   `"ExternCrateDecl"`. Aliased form stores the alias in `namespace`.
/// - A `"rust.kind"` annotation (`HashMap<String, String>`) that maps each
///   specifier string to its kind (`"CrateRelative"`, `"SuperRelative"`,
///   `"SelfRelative"`, `"ExternCrate"`, `"ModDeclaration"`, `"ExternCrateDecl"`).
/// - A `"rust.cfg"` annotation (`HashMap<String, String>`) populated when items
///   carry a `#[cfg(...)]` attribute; maps each specifier to the cfg condition.
/// - A `"rust.path_override"` annotation (`HashMap<String, Vec<String>>`) populated
///   when `mod` items carry a `#[path = "..."]` attribute; maps the mod name to
///   one entry for each declaration of that name, in source order. An entry is
///   the overridden path string, or an empty string for a declaration without
///   the attribute.
/// - A `"rust.visibility"` annotation (`HashMap<String, String>`) populated for
///   items with an explicit visibility modifier; maps each specifier to the
///   modifier text (`"pub"`, `"pub(crate)"`, `"pub(super)"`, etc.).
///
/// Rust has no dynamic `import()` expressions, so no `ImportRecord` with
/// `is_dynamic = true` is produced.
#[derive(Debug)]
pub struct RustParser;

impl RustParser {
    /// Creates a new `RustParser`.
    ///
    /// The parser is stateless; creating multiple instances is cheap and safe.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustParser {
    /// Creates a default `RustParser`.
    ///
    /// Equivalent to [`RustParser::new`]; provided so the struct can be used
    /// in contexts that require `Default`.
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for RustParser {
    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    /// Parses Rust source and returns import and export records.
    ///
    /// Walks top-level items in the `source_file` node. Handles
    /// `use_declaration`, `mod_item`, `extern_crate_declaration`,
    /// and `expression_statement` (for `include!` macros).
    ///
    /// For `use_declaration` and `mod_item` nodes the parser also inspects
    /// all immediately preceding `attribute_item` siblings to populate the
    /// `rust.cfg`, `rust.path_override`, and `rust.visibility` annotations.
    /// Parse errors are silently tolerated — tree-sitter always returns a
    /// best-effort tree even for malformed input.
    fn parse(
        &self,
        source: &str,
        _path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let source_bytes = source.as_bytes();

        let mut ts_parser = tree_sitter::Parser::new();
        ts_parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("tree-sitter-rust grammar must load successfully");

        // tree-sitter always returns a tree — even on parse errors it produces
        // a best-effort result with ERROR nodes embedded. We proceed with that
        // best-effort tree rather than failing.
        let tree = ts_parser
            .parse(source_bytes, None)
            .expect("tree-sitter::Parser::parse must return a tree for non-empty grammars");

        let root = tree.root_node();

        let mut imports = Vec::new();
        let mut exports = Vec::new();
        let mut annotations = Annotations::new();
        let mut rust_kinds: HashMap<String, String> = HashMap::new();
        let mut rust_kinds_also: HashMap<String, Vec<String>> = HashMap::new();
        let mut rust_cfg: HashMap<String, String> = HashMap::new();
        let mut rust_path_overrides: HashMap<String, Vec<String>> = HashMap::new();
        let mut rust_visibility: HashMap<String, String> = HashMap::new();
        let mut declared_modules: Vec<String> = Vec::new();
        let mut mod_cfgs: HashMap<String, Vec<Option<String>>> = HashMap::new();

        // Collect top-level children into a Vec so we can look back at
        // preceding siblings when processing each annotated item.
        let top_level: Vec<tree_sitter::Node<'_>> = {
            let mut cur = root.walk();
            root.children(&mut cur).collect()
        };

        for (idx, child) in top_level.iter().enumerate() {
            let span = Span {
                start: child.start_byte() as u32,
                end: child.end_byte() as u32,
            };
            match child.kind() {
                "use_declaration" => {
                    let attrs = outer_attributes(&top_level, idx);

                    // Extract the visibility modifier text if present.
                    let visibility_text = extract_visibility_text(child, source_bytes);

                    // Check for a visibility_modifier child to detect `pub use`.
                    let is_pub = visibility_text.is_some();

                    if let Some(argument) = child.child_by_field_name("argument") {
                        // Collect imports starting at the current length so we
                        // can derive ExportRecords for the newly-added entries.
                        let imports_before = imports.len();
                        extract_use_tree(
                            &argument,
                            source_bytes,
                            span,
                            "",
                            interner,
                            &mut UseKinds {
                                kinds: &mut rust_kinds,
                                also: &mut rust_kinds_also,
                            },
                            &mut imports,
                        );
                        if is_pub {
                            // For each newly-emitted ImportRecord, produce the
                            // corresponding ExportRecord.
                            for imp in &imports[imports_before..] {
                                let export = export_from_import(imp, interner, span);
                                exports.push(export);
                            }
                        }

                        // Populate per-specifier annotation entries for every
                        // import produced by this use declaration.
                        for imp in &imports[imports_before..] {
                            let spec = imp.specifier.resolve(interner).to_owned();

                            if let Some(vis) = &visibility_text {
                                rust_visibility.insert(spec.clone(), vis.clone());
                            }

                            if let Some(cfg_cond) = find_cfg_condition(&attrs, source_bytes) {
                                rust_cfg.insert(spec, cfg_cond);
                            }
                            // #[path] on use declarations is not meaningful in
                            // Rust — only mod items support path overrides.
                        }
                    }
                }
                "mod_item" => {
                    if let Some(body) = child.child_by_field_name("body") {
                        let attrs = outer_attributes(&top_level, idx);
                        let name = child
                            .child_by_field_name("name")
                            .and_then(|node| node.utf8_text(source_bytes).ok());
                        if let Some(segment) =
                            name.and_then(|name| inline_segment(name, &attrs, source_bytes))
                        {
                            for nested in inline_mod_declarations(body, &segment, source_bytes) {
                                rust_kinds.insert(
                                    nested.specifier.clone(),
                                    RustKind::ModDeclaration.as_str().to_owned(),
                                );
                                rust_path_overrides
                                    .entry(nested.specifier.clone())
                                    .or_default()
                                    .extend(nested.path_overrides);
                                imports.push(ImportRecord {
                                    all_specifiers_type: false,
                                    specifier: ModuleSpecifier::new(
                                        interner.intern(&nested.specifier),
                                    ),
                                    names: vec![],
                                    default: None,
                                    namespace: None,
                                    is_type_only: false,
                                    is_side_effect: true,
                                    is_dynamic: false,
                                    span: nested.span,
                                });
                            }
                        }
                        continue;
                    }
                    if let Some(name_node) = child.child_by_field_name("name") {
                        let name = match name_node.utf8_text(source_bytes) {
                            Ok(t) => t,
                            Err(_) => continue,
                        };

                        // Inspect preceding attribute_item siblings.
                        let attrs = outer_attributes(&top_level, idx);
                        let visibility_text = extract_visibility_text(child, source_bytes);

                        rust_kinds.insert(
                            name.to_owned(),
                            RustKind::ModDeclaration.as_str().to_owned(),
                        );
                        declared_modules.push(name.to_owned());

                        if let Some(vis) = &visibility_text {
                            rust_visibility.insert(name.to_owned(), vis.clone());
                        }

                        mod_cfgs
                            .entry(name.to_owned())
                            .or_default()
                            .push(find_cfg_condition(&attrs, source_bytes));

                        rust_path_overrides
                            .entry(name.to_owned())
                            .or_default()
                            .extend(path_override_entries(&attrs, source_bytes));

                        let specifier = ModuleSpecifier::new(interner.intern(name));
                        imports.push(ImportRecord {
                            all_specifiers_type: false,
                            specifier,
                            names: vec![],
                            default: None,
                            namespace: None,
                            is_type_only: false,
                            is_side_effect: true,
                            is_dynamic: false,
                            span,
                        });

                        // `pub mod` also exports the module name as a Named export.
                        if visibility_text.is_some() {
                            let sym = SymbolId::new(interner.intern(name));
                            exports.push(ExportRecord {
                                all_specifiers_type: false,
                                kind: ExportKind::Named,
                                names: vec![ExportedName {
                                    local: sym,
                                    exported: sym,
                                }],
                                is_type_only: false,
                                span,
                            });
                        }
                    }
                }
                "extern_crate_declaration" => {
                    if let Some(name_node) = child.child_by_field_name("name") {
                        let name = match name_node.utf8_text(source_bytes) {
                            Ok(t) => t,
                            Err(_) => continue,
                        };
                        rust_kinds.insert(
                            name.to_owned(),
                            RustKind::ExternCrateDecl.as_str().to_owned(),
                        );
                        let specifier = ModuleSpecifier::new(interner.intern(name));

                        // Optional alias stored in the `alias` field.
                        let namespace = child.child_by_field_name("alias").and_then(|alias| {
                            alias
                                .utf8_text(source_bytes)
                                .ok()
                                .map(|t| SymbolId::new(interner.intern(t)))
                        });

                        imports.push(ImportRecord {
                            all_specifiers_type: false,
                            specifier,
                            names: vec![],
                            default: None,
                            namespace,
                            is_type_only: false,
                            is_side_effect: false,
                            is_dynamic: false,
                            span,
                        });
                    }
                }
                _ => {}
            }
        }

        for (name, conditions) in mod_cfgs {
            if let Some(condition) = any_condition(conditions) {
                rust_cfg.insert(name, condition);
            }
        }

        for module in &declared_modules {
            mark_glob_use_of_declared_module(&mut rust_kinds, module);
        }

        if !rust_kinds.is_empty() {
            annotations.set_map(&RUST_KIND, &rust_kinds);
        }
        if !rust_kinds_also.is_empty() {
            annotations.set_map(&RUST_KIND_ALSO, &rust_kinds_also);
        }
        if !rust_cfg.is_empty() {
            annotations.set_map(&RUST_CFG, &rust_cfg);
        }
        rust_path_overrides.retain(|_, entries| entries.iter().any(|entry| !entry.is_empty()));
        if !rust_path_overrides.is_empty() {
            annotations.set_map(&RUST_PATH_OVERRIDE, &rust_path_overrides);
        }
        if !rust_visibility.is_empty() {
            annotations.set_map(&RUST_VISIBILITY, &rust_visibility);
        }

        ParsedFile {
            file_id,
            imports,
            exports,
            annotations,
        }
    }
}

/// Returns the text of the `visibility_modifier` child of `node`, if present.
///
/// Used to detect `pub use`, `pub mod`, `pub(crate) mod`, etc. at the top level
/// of the source file. Returns the full source text of the `visibility_modifier`
/// child (e.g. `"pub"`, `"pub(crate)"`, `"pub(super)"`, `"pub(in path::to)"`)
/// or `None` if the node has no visibility modifier. Only direct children are
/// checked; nested visibility within a block is irrelevant for top-level
/// import/export extraction.
fn extract_visibility_text(node: &tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            return child.utf8_text(source).ok().map(str::to_owned);
        }
    }
    None
}

struct NestedModDeclaration {
    specifier: String,
    path_overrides: Vec<String>,
    span: Span,
}

fn inline_mod_declarations(
    body: tree_sitter::Node<'_>,
    prefix: &str,
    source: &[u8],
) -> Vec<NestedModDeclaration> {
    let mut found = Vec::new();
    let mut pending = vec![(body, prefix.to_owned())];
    while let Some((block, block_prefix)) = pending.pop() {
        let items: Vec<tree_sitter::Node<'_>> = {
            let mut cur = block.walk();
            block.children(&mut cur).collect()
        };
        for (idx, item) in items.iter().enumerate() {
            if item.kind() != "mod_item" {
                continue;
            }
            let Some(name) = item
                .child_by_field_name("name")
                .and_then(|node| node.utf8_text(source).ok())
            else {
                continue;
            };
            let attrs = outer_attributes(&items, idx);
            match item.child_by_field_name("body") {
                Some(inner) => {
                    if let Some(segment) = inline_segment(name, &attrs, source) {
                        pending.push((inner, format!("{block_prefix}::{segment}")));
                    }
                }
                None => found.push(NestedModDeclaration {
                    specifier: nested_mod_specifier(&block_prefix, name),
                    path_overrides: path_override_entries(&attrs, source),
                    span: Span {
                        start: item.start_byte() as u32,
                        end: item.end_byte() as u32,
                    },
                }),
            }
        }
    }
    found
}

fn any_condition(conditions: Vec<Option<String>>) -> Option<String> {
    let mut distinct: Vec<String> = Vec::new();
    for condition in conditions {
        let condition = condition?;
        if !distinct.contains(&condition) {
            distinct.push(condition);
        }
    }
    match distinct.len() {
        0 => None,
        1 => distinct.pop(),
        _ => Some(format!("any({})", distinct.join(", "))),
    }
}

/// Returns the outer attributes of the item at `idx` in `siblings`, in source order.
///
/// tree-sitter-rust puts outer attributes before their item as sibling nodes.
/// Line, block and doc comments between them are skipped, as rustc does.
pub fn outer_attributes<'tree>(
    siblings: &'tree [tree_sitter::Node<'tree>],
    idx: usize,
) -> Vec<tree_sitter::Node<'tree>> {
    let mut attrs = Vec::new();
    let mut i = idx;
    while i > 0 {
        i -= 1;
        match siblings[i].kind() {
            "attribute_item" => attrs.push(siblings[i]),
            "line_comment" | "block_comment" => {}
            _ => break,
        }
    }
    // Reverse so that the topmost attribute comes first (source order).
    attrs.reverse();
    attrs
}

/// Searches a list of `attribute_item` nodes for a `#[cfg(...)]` attribute and
/// returns the cfg condition string (the inner content of the `(...)` argument),
/// or `None` if no such attribute exists.
///
/// Only the first `cfg` attribute found is returned. The condition string is
/// the raw text between the outer parentheses of the `token_tree` argument, for
/// example:
/// - `#[cfg(test)]` → `"test"`
/// - `#[cfg(feature = "serde")]` → `r#"feature = "serde""#`
/// - `#[cfg(not(test))]` → `"not(test)"`
fn find_cfg_condition(attrs: &[tree_sitter::Node<'_>], source: &[u8]) -> Option<String> {
    for attr_item in attrs {
        // attribute_item structure: `# [ attribute ]`
        // Collect children of the attribute_item to find the inner `attribute` node.
        // We collect into a Vec to avoid borrow-checker issues with tree-sitter
        // cursors that must outlive the iterator.
        let attr_item_children: Vec<tree_sitter::Node<'_>> = {
            let mut cur = attr_item.walk();
            attr_item.children(&mut cur).collect()
        };
        let attr_node = match attr_item_children.iter().find(|n| n.kind() == "attribute") {
            Some(n) => *n,
            None => continue,
        };

        // Collect children of the attribute node (identifier + optional token_tree).
        let attr_children: Vec<tree_sitter::Node<'_>> = {
            let mut cur = attr_node.walk();
            attr_node.children(&mut cur).collect()
        };

        // First child of attribute is the path (identifier like "cfg").
        let name_node = match attr_children.first() {
            Some(n) => n,
            None => continue,
        };
        let name_text = match name_node.utf8_text(source) {
            Ok(t) => t,
            Err(_) => continue,
        };
        if unraw(name_text) != "cfg" {
            continue;
        }

        // Find the token_tree sibling — it holds the condition in parens.
        for sibling in &attr_children {
            if sibling.kind() == "token_tree" {
                let raw = match sibling.utf8_text(source) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                // Strip surrounding `(` and `)` to yield the inner condition.
                let condition = raw
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(raw);
                return Some(condition.to_owned());
            }
        }
    }
    None
}

/// Searches a list of `attribute_item` nodes for a `#[path = "..."]` attribute
/// and returns the path string value, or `None` if no such attribute exists.
///
/// The path value is the content of the string literal — e.g. for
/// `#[path = "custom_path.rs"]` the returned string is `"custom_path.rs"` (no
/// surrounding quote characters).
fn find_path_override(
    attrs: &[tree_sitter::Node<'_>],
    source: &[u8],
    read_raw: bool,
) -> Option<String> {
    for attr_item in attrs {
        // Collect children of the attribute_item to find the inner `attribute` node.
        let attr_item_children: Vec<tree_sitter::Node<'_>> = {
            let mut cur = attr_item.walk();
            attr_item.children(&mut cur).collect()
        };
        let attr_node = match attr_item_children.iter().find(|n| n.kind() == "attribute") {
            Some(n) => *n,
            None => continue,
        };

        // Collect children of the attribute node (identifier + "=" + string_literal).
        let attr_children: Vec<tree_sitter::Node<'_>> = {
            let mut cur = attr_node.walk();
            attr_node.children(&mut cur).collect()
        };

        // The first token of the attribute is the identifier ("path").
        if attribute_name(&attr_children, source) != Some("path") {
            continue;
        }

        // Find the string_literal child — it holds the path value.
        for sibling in &attr_children {
            if read_raw && sibling.kind() == "raw_string_literal" {
                return raw_string_value(*sibling, source);
            }
            if sibling.kind() == "string_literal" {
                // string_literal has a string_content named child (without quotes).
                let sl_children: Vec<tree_sitter::Node<'_>> = {
                    let mut sl_cur = sibling.walk();
                    sibling.children(&mut sl_cur).collect()
                };
                for sl_child in &sl_children {
                    if sl_child.kind() == "string_content" {
                        return sl_child.utf8_text(source).ok().map(str::to_owned);
                    }
                }
                // Fallback: strip surrounding quotes from the whole literal.
                let raw = match sibling.utf8_text(source) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                return Some(raw.trim_matches('"').to_owned());
            }
        }
    }
    None
}

fn raw_string_value(node: tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let text = node.utf8_text(source).ok()?.strip_prefix('r')?;
    let hashes = text.len() - text.trim_start_matches('#').len();
    let inner = text[hashes..].strip_prefix('"')?;
    let inner = inner.strip_suffix(&"#".repeat(hashes))?.strip_suffix('"')?;
    Some(inner.to_owned())
}

fn path_override_entries(attrs: &[tree_sitter::Node<'_>], source: &[u8]) -> Vec<String> {
    if let Some(path) = find_path_override(attrs, source, true) {
        return vec![path];
    }
    let mut entries = vec![String::new()];
    for path in cfg_attr_paths(attrs, source) {
        if !entries.contains(&path) {
            entries.push(path);
        }
    }
    entries
}

/// The text of a node from its leaf tokens, so that spaces, newlines and comments do not count.
pub fn leaf_text(node: tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut leaves = Vec::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if is_comment(&node) {
            continue;
        }
        if node.child_count() == 0 {
            leaves.push(node.utf8_text(source).ok()?);
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<tree_sitter::Node<'_>> = node.children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
    Some(leaves.concat())
}

/// An identifier without its raw prefix: `r#cfg_attr` and `cfg_attr` name the same thing.
pub fn unraw(text: &str) -> &str {
    text.strip_prefix("r#").unwrap_or(text)
}

/// The name of an attribute, read from its first token. Comments and `r#` do not count.
fn attribute_name<'s>(children: &[tree_sitter::Node<'_>], source: &'s [u8]) -> Option<&'s str> {
    let name = children.iter().find(|node| !is_comment(node))?;
    Some(unraw(name.utf8_text(source).ok()?))
}

fn is_comment(node: &tree_sitter::Node<'_>) -> bool {
    node.kind().ends_with("comment")
}

/// What an outer attribute says about the path of a module, read from its tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathAttribute {
    /// The attribute does not set a path.
    None,
    /// `#[path = "..."]`.
    Path,
    /// `#[cfg_attr(<cfg>, path = "...")]`, also nested, or an attribute that did not parse.
    CfgAttrPath,
    /// A `cfg_attr` nested deeper than the reader follows. It can hold a path.
    TooDeep,
}

const CFG_ATTR_DEPTH: usize = 8;

/// Reads an `attribute_item` from its syntax nodes, so that spaces, newlines and comments
/// between the tokens do not change the result. An attribute with a syntax error is a
/// `CfgAttrPath`, the wide answer.
pub fn path_attribute(attr_item: tree_sitter::Node<'_>, source: &[u8]) -> PathAttribute {
    let mut item_cursor = attr_item.walk();
    let attribute = attr_item
        .children(&mut item_cursor)
        .find(|node| node.kind() == "attribute");
    let Some(attribute) = attribute else {
        return if attr_item.has_error() {
            PathAttribute::CfgAttrPath
        } else {
            PathAttribute::None
        };
    };
    let mut attribute_cursor = attribute.walk();
    let children: Vec<tree_sitter::Node<'_>> = attribute.children(&mut attribute_cursor).collect();
    let fallback = if attr_item.has_error() {
        PathAttribute::CfgAttrPath
    } else {
        PathAttribute::None
    };
    match attribute_name(&children, source) {
        Some("path") if children.iter().any(|node| node.kind() == "=") => PathAttribute::Path,
        Some("cfg_attr") => {
            let tree = children.iter().find(|node| node.kind() == "token_tree");
            match tree.map(|tree| cfg_attr_path_entries(*tree, source, 0)) {
                Some(Some(entries)) if entries.is_empty() => fallback,
                Some(Some(_)) => PathAttribute::CfgAttrPath,
                Some(None) => PathAttribute::TooDeep,
                None => fallback,
            }
        }
        _ => fallback,
    }
}

/// The paths of the `path = "..."` entries of a `cfg_attr` token tree, also of nested `cfg_attr`.
///
/// An entry that names `path` but not a string literal gives an empty string, which is not
/// followed. `None` means that the nesting is too deep to read.
fn cfg_attr_path_entries(
    tree: tree_sitter::Node<'_>,
    source: &[u8],
    depth: usize,
) -> Option<Vec<String>> {
    if depth > CFG_ATTR_DEPTH {
        return None;
    }
    let mut cursor = tree.walk();
    let tokens: Vec<tree_sitter::Node<'_>> = tree
        .children(&mut cursor)
        .filter(|node| !is_comment(node))
        .collect();
    let text = |node: &tree_sitter::Node<'_>| node.utf8_text(source).ok();
    let comma = tokens.iter().position(|token| text(token) == Some(","))?;
    let mut paths = Vec::new();
    for window in tokens[comma + 1..].windows(3) {
        let [name, equals, value] = window else {
            continue;
        };
        if is_path_name(name, source) && text(equals) == Some("=") {
            let path = match value.kind() {
                "raw_string_literal" => raw_string_value(*value, source),
                "string_literal" => text(value).map(|raw| raw.trim_matches('"').to_owned()),
                _ => Some(String::new()),
            };
            paths.extend(path);
        }
    }
    for window in tokens[comma + 1..].windows(2) {
        if text(&window[0]).map(unraw) == Some("cfg_attr") && window[1].kind() == "token_tree" {
            paths.extend(cfg_attr_path_entries(window[1], source, depth + 1)?);
        }
    }
    Some(paths)
}

fn is_path_name(node: &tree_sitter::Node<'_>, source: &[u8]) -> bool {
    node.utf8_text(source).ok().map(unraw) == Some("path")
}

fn cfg_attr_paths(attrs: &[tree_sitter::Node<'_>], source: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    for attr_item in attrs {
        let mut item_cursor = attr_item.walk();
        let Some(attribute) = attr_item
            .children(&mut item_cursor)
            .find(|node| node.kind() == "attribute")
        else {
            continue;
        };
        let mut attribute_cursor = attribute.walk();
        let children: Vec<tree_sitter::Node<'_>> =
            attribute.children(&mut attribute_cursor).collect();
        if attribute_name(&children, source) != Some("cfg_attr") {
            continue;
        }
        let Some(tree) = children.iter().find(|node| node.kind() == "token_tree") else {
            continue;
        };
        let entries = cfg_attr_path_entries(*tree, source, 0).unwrap_or_default();
        paths.extend(entries.into_iter().filter(|path| !path.is_empty()));
    }
    paths
}

/// Derives an [`ExportRecord`] from an [`ImportRecord`] emitted by a `pub use`
/// statement.
///
/// The export kind is determined by the presence of a wildcard namespace:
/// - `namespace = Some("*")` → [`ExportKind::ReExportWildcard`]
/// - otherwise → [`ExportKind::ReExportNamed`]
///
/// The `source` of the export is the same interned specifier as the import's
/// `specifier`.
fn export_from_import(imp: &ImportRecord, interner: &Interner, span: Span) -> ExportRecord {
    let kind = if imp.namespace.is_some_and(|ns| ns.resolve(interner) == "*") {
        ExportKind::ReExportWildcard {
            source: imp.specifier,
        }
    } else {
        ExportKind::ReExportNamed {
            source: imp.specifier,
        }
    };
    ExportRecord {
        all_specifiers_type: false,
        kind,
        names: vec![],
        is_type_only: false,
        span,
    }
}

/// Walks a use tree node with an explicit stack and appends `ImportRecord` entries to
/// `out`.
///
/// `prefix` is the accumulated path from parent `scoped_use_list` nodes. Each
/// leaf of the use tree produces exactly one `ImportRecord`. The kind is
/// determined from the leftmost token in the entire path (including `prefix`).
///
/// Tree shapes handled:
/// - `identifier` — bare leaf (e.g. `HashMap`, `config`)
/// - `scoped_identifier` — multi-segment path (e.g. `utils::helper`)
/// - `use_as_clause` — aliased leaf (e.g. `HashMap as HM`)
/// - `scoped_use_list` — `<path>::{…}` — recurse with accumulated prefix
/// - `use_list` — `{…}` — recurse each item with the current prefix
/// - `use_wildcard` — `<path>::*` or bare `*` — emit a wildcard record
/// - `self` — the `self` keyword inside a use list — emit the parent path as
///   the specifier (leaf = parent path itself)
/// - `crate` / `super` — bare keyword prefixes with no path after them; skip
fn extract_use_tree<'tree>(
    node: &tree_sitter::Node<'tree>,
    source: &[u8],
    span: Span,
    prefix: &str,
    interner: &mut Interner,
    rust_kinds: &mut UseKinds<'_>,
    out: &mut Vec<ImportRecord>,
) {
    let mut pending = vec![(*node, prefix.to_owned())];
    while let Some((node, prefix)) = pending.pop() {
        let children = extract_use_node(&node, source, span, &prefix, interner, rust_kinds, out);
        pending.extend(children);
    }
}

fn extract_use_node<'tree>(
    node: &tree_sitter::Node<'tree>,
    source: &[u8],
    span: Span,
    prefix: &str,
    interner: &mut Interner,
    rust_kinds: &mut UseKinds<'_>,
    out: &mut Vec<ImportRecord>,
) -> Vec<(tree_sitter::Node<'tree>, String)> {
    match node.kind() {
        "scoped_use_list" => {
            // `<path>::{<list>}` — extract the path prefix and recurse into the list.
            //
            // The `path` field holds the LHS path (e.g. `std::collections` or
            // `super`). The `list` field holds the `use_list` node.
            let path_node = match node.child_by_field_name("path") {
                Some(n) => n,
                None => return Vec::new(),
            };
            let list_node = match node.child_by_field_name("list") {
                Some(n) => n,
                None => return Vec::new(),
            };

            // Build the new accumulated prefix by concatenating the parent
            // prefix with the text of the path node.
            let Some(path_text) = leaf_text(path_node, source) else {
                return Vec::new();
            };
            let new_prefix = build_prefix(prefix, &path_text);

            return vec![(list_node, new_prefix)];
        }

        "use_list" => {
            // `{<item>, <item>, …}` — iterate the named children (skipping
            // punctuation tokens like `{`, `}`, `,`).
            let mut cursor = node.walk();
            let items: Vec<_> = node
                .children(&mut cursor)
                .filter(|child| !matches!(child.kind(), "{" | "}" | ","))
                .collect();
            return items
                .into_iter()
                .rev()
                .map(|child| (child, prefix.to_owned()))
                .collect();
        }

        "use_wildcard" => {
            // `<path>::*` — the path before `*` plus a `::*` suffix becomes the specifier.
            //
            // The path can be a `scoped_identifier`, an `identifier`, `crate`,
            // `super`, or `self`. Everything up to (but not including) the `*`
            // child is the path.
            let wildcard_path = build_wildcard_path(node, source);
            let full_path = if wildcard_path.is_empty() {
                prefix.to_owned()
            } else {
                build_prefix(prefix, &wildcard_path)
            };
            let (kind, module_path) = classify_and_strip(&full_path);
            let glob_specifier = glob_specifier(module_path);
            let specifier_str = glob_specifier.as_str();

            let replaced = rust_kinds
                .kinds
                .insert(specifier_str.to_owned(), kind.as_str().to_owned());
            note_replaced_kind(rust_kinds.also, specifier_str, replaced, kind);
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            let star = SymbolId::new(interner.intern("*"));
            out.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![],
                default: None,
                namespace: Some(star),
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span,
            });
        }

        "self" => {
            // `use foo::{self, …}` — `self` is the module itself; emit the
            // parent prefix as the specifier (stripping the leading keyword).
            if prefix.is_empty() {
                return Vec::new();
            }
            let (kind, specifier_str) = classify_and_strip(prefix);
            record_use_kind(rust_kinds, specifier_str, kind);
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span,
            });
        }

        "identifier" => {
            // Simple bare name leaf (e.g. `HashMap`, `config`).
            let name = match node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return Vec::new(),
            };
            let full_path = build_prefix(prefix, name);
            let (kind, specifier_str) = classify_and_strip(&full_path);
            record_use_kind(rust_kinds, specifier_str, kind);
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span,
            });
        }

        "scoped_identifier" => {
            // Multi-segment path leaf (e.g. `utils::helper`, `collections::HashMap`).
            let Some(path_text) = leaf_text(*node, source) else {
                return Vec::new();
            };
            let full_path = build_prefix(prefix, &path_text);
            let (kind, specifier_str) = classify_and_strip(&full_path);
            record_use_kind(rust_kinds, specifier_str, kind);
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span,
            });
        }

        "use_as_clause" => {
            // `<path> as <alias>` — the path is either an `identifier` or a
            // `scoped_identifier`. The alias becomes the local binding name and
            // the last segment of the path becomes the imported name.
            let path_node = match node.child_by_field_name("path") {
                Some(n) => n,
                None => return Vec::new(),
            };
            let alias_node = match node.child_by_field_name("alias") {
                Some(n) => n,
                None => return Vec::new(),
            };
            let alias_text = match alias_node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return Vec::new(),
            };
            let Some(path_text) = leaf_text(path_node, source) else {
                return Vec::new();
            };

            // The last segment of the path is the imported symbol name.
            let imported_name = last_segment(&path_text);

            let full_path = build_prefix(prefix, &path_text);
            let (kind, specifier_str) = classify_and_strip(&full_path);

            record_use_kind(rust_kinds, specifier_str, kind);
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            let local = SymbolId::new(interner.intern(alias_text));
            let imported = SymbolId::new(interner.intern(imported_name));
            out.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![ImportedName { local, imported }],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span,
            });
        }

        // Bare keyword nodes that appear directly as the use_declaration's
        // argument (e.g. `use crate;`, `use super;`, `use self;`) — unusual
        // in practice; skip.
        "crate" | "super" => {}

        // Unknown or unsupported node kinds — skip silently.
        _ => {}
    }
    Vec::new()
}

/// Collects the path text from a `use_wildcard` node, excluding the `*` child.
///
/// A `use_wildcard` node looks like `<path>::*`. The path child can be a
/// `scoped_identifier`, an `identifier`, `crate`, `super`, or `self`. This
/// function returns the text of that path child. If there is no path child (a
/// bare `*`, which is not valid Rust but which tree-sitter may produce on error
/// recovery), it returns an empty string.
fn build_wildcard_path(node: &tree_sitter::Node<'_>, source: &[u8]) -> String {
    // Walk children and collect everything that is not `::` or `*`.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "::" | "*" => continue,
            kind if kind.ends_with("comment") => continue,
            _ => {
                if let Some(text) = leaf_text(child, source) {
                    return text;
                }
            }
        }
    }
    String::new()
}

/// Combines an accumulated `prefix` with a new `segment`, joining with `::`.
///
/// Returns the segment unchanged when the prefix is empty, avoiding a spurious
/// leading `::`.
fn build_prefix(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else {
        format!("{}::{}", prefix, segment)
    }
}

pub const GLOB_SPECIFIER_SUFFIX: &str = "::*";

pub const NESTED_MOD_SPECIFIER_PREFIX: &str = "mod ";

pub const INLINE_PATH_MARKER: char = '@';

fn inline_segment(name: &str, attrs: &[tree_sitter::Node<'_>], source: &[u8]) -> Option<String> {
    match find_path_override(attrs, source, true) {
        None => Some(name.to_owned()),
        Some(path) if !path.contains("::") => Some(format!("{name}{INLINE_PATH_MARKER}{path}")),
        Some(_) if find_path_override(attrs, source, false).is_some() => None,
        Some(_) => Some(name.to_owned()),
    }
}

pub fn inline_segment_parts(segment: &str) -> (&str, Option<&str>) {
    match segment.split_once(INLINE_PATH_MARKER) {
        Some((name, path)) => (name, Some(path)),
        None => (segment, None),
    }
}

fn nested_mod_specifier(inline_modules: &str, name: &str) -> String {
    format!("{NESTED_MOD_SPECIFIER_PREFIX}{inline_modules}::{name}")
}

pub fn split_mod_declaration_specifier(specifier: &str) -> (&str, &str) {
    match specifier.strip_prefix(NESTED_MOD_SPECIFIER_PREFIX) {
        Some(path) => path.rsplit_once("::").unwrap_or(("", path)),
        None => ("", specifier),
    }
}

fn glob_specifier(module_path: &str) -> String {
    if module_path.is_empty() {
        String::new()
    } else {
        format!("{module_path}{GLOB_SPECIFIER_SUFFIX}")
    }
}

fn mark_glob_use_of_declared_module(kinds: &mut HashMap<String, String>, module: &str) {
    if let Some(kind) = kinds.get_mut(&glob_specifier(module)) {
        if kind == RustKind::ExternCrate.as_str() || kind == RustKind::SelfRelative.as_str() {
            *kind = RustKind::ModDeclaration.as_str().to_owned();
        }
    }
}

struct UseKinds<'a> {
    kinds: &'a mut HashMap<String, String>,
    also: &'a mut HashMap<String, Vec<String>>,
}

fn record_use_kind(maps: &mut UseKinds<'_>, specifier: &str, kind: RustKind) {
    let UseKinds { kinds, also } = maps;
    let names_the_declared_module = matches!(kind, RustKind::ExternCrate | RustKind::SelfRelative)
        && kinds
            .get(specifier)
            .is_some_and(|known| known == RustKind::ModDeclaration.as_str());
    if names_the_declared_module {
        return;
    }
    let replaced = kinds.insert(specifier.to_owned(), kind.as_str().to_owned());
    note_replaced_kind(also, specifier, replaced, kind);
}

fn note_replaced_kind(
    kinds_also: &mut HashMap<String, Vec<String>>,
    specifier: &str,
    replaced: Option<String>,
    kind: RustKind,
) {
    let Some(replaced) = replaced else {
        return;
    };
    let is_use_kind = [
        RustKind::CrateRelative,
        RustKind::SuperRelative,
        RustKind::SelfRelative,
        RustKind::ExternCrate,
    ]
    .iter()
    .any(|known| known.as_str() == replaced);
    if is_use_kind && replaced != kind.as_str() {
        let entry = kinds_also.entry(specifier.to_owned()).or_default();
        if !entry.contains(&replaced) {
            entry.push(replaced);
        }
    }
}

/// Classifies the [`RustKind`] of a full path string and strips its leading
/// keyword prefix, returning `(kind, specifier_str)`.
///
/// Examples:
/// - `"crate::foo::Bar"` → `(CrateRelative, "foo::Bar")`
/// - `"super::util"` → `(SuperRelative, "util")`
/// - `"self::helper"` → `(SelfRelative, "helper")`
/// - `"serde::Serialize"` → `(ExternCrate, "serde::Serialize")`
/// - `"crate"` → `(CrateRelative, "")` — bare `crate` keyword
/// - `"super"` → `(SuperRelative, "")` — bare `super` keyword
fn classify_and_strip(full_path: &str) -> (RustKind, &str) {
    let full_path = full_path.strip_prefix("::").unwrap_or(full_path);
    if let Some(rest) = full_path.strip_prefix("crate::") {
        (RustKind::CrateRelative, rest)
    } else if full_path == "crate" {
        (RustKind::CrateRelative, "")
    } else if let Some(rest) = full_path.strip_prefix("super::") {
        (RustKind::SuperRelative, rest)
    } else if full_path == "super" {
        (RustKind::SuperRelative, "")
    } else if let Some(rest) = full_path.strip_prefix("self::") {
        (RustKind::SelfRelative, rest)
    } else if full_path == "self" {
        (RustKind::SelfRelative, "")
    } else {
        (RustKind::ExternCrate, full_path)
    }
}

/// Returns the last `::`-delimited segment of a path string.
///
/// For example:
/// - `"collections::HashMap"` → `"HashMap"`
/// - `"HashMap"` → `"HashMap"`
///
/// Used when building `ImportedName.imported` for aliased imports inside use
/// lists — the imported symbol is always the last named segment of the path.
fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}
