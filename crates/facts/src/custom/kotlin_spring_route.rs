//! `KotlinSpringRouteCollector` — extracts Spring route annotations from Kotlin files.
//!
//! Walks the tree-sitter Kotlin AST looking for `@RestController` and `@Controller`
//! classes, then extracts route metadata from class-level `@RequestMapping` and
//! method-level `@GetMapping`, `@PostMapping`, `@PutMapping`, `@DeleteMapping`, and
//! `@PatchMapping` annotations. Composed class-prefix + method-path pairs are stored
//! as a `"spring.route"` JSON annotation on the collector output.

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Typed annotation key for Spring route annotations extracted from Kotlin controllers.
pub const SPRING_ROUTE: AnnotationKey<Vec<SpringRoute>> =
    AnnotationKey::new("spring.route", TypeTag::VecSpringRoute);

/// The languages handled by `KotlinSpringRouteCollector`.
///
/// Only Kotlin files are processed; all other languages short-circuit to
/// `CollectorOutput::default()`.
static KOTLIN_LANGUAGES: &[Language] = &[Language::Kotlin];

/// Extracts Spring MVC/WebFlux route annotations from Kotlin source files.
///
/// Scans every `class_declaration` in the file. A class qualifies when its
/// `modifiers` block contains an `@RestController` or `@Controller` annotation.
/// For each qualifying class the collector:
///
/// 1. Reads an optional class-level `@RequestMapping` path to use as a prefix.
/// 2. Iterates `function_declaration` nodes inside `class_body`.
/// 3. For each method annotated with one of the five HTTP-verb mappings
///    (`@GetMapping`, `@PostMapping`, `@PutMapping`, `@DeleteMapping`,
///    `@PatchMapping`) it records a [`SpringRoute`] with the composed path.
///
/// Results are stored under the annotation key `"spring.route"` as a JSON
/// array so consumers can deserialize them as `Vec<serde_json::Value>`.
#[derive(Debug)]
pub struct KotlinSpringRouteCollector;

impl KotlinSpringRouteCollector {
    /// Creates a new `KotlinSpringRouteCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for KotlinSpringRouteCollector {
    /// Returns a new `KotlinSpringRouteCollector`.
    fn default() -> Self {
        Self::new()
    }
}

/// A single resolved Spring route extracted from a Kotlin controller.
///
/// The `method` field holds the HTTP verb in uppercase (e.g. `"GET"`). The
/// `path` field is the composed URL path, merging any class-level
/// `@RequestMapping` prefix with the method-level mapping path.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpringRoute {
    /// HTTP verb in uppercase (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Composed URL path (e.g. `"/api/users/{id}"`).
    pub path: String,
}

impl soll_core::annotations::OrderedPayload for SpringRoute {}

impl FactCollector for KotlinSpringRouteCollector {
    fn name(&self) -> &str {
        "KotlinSpringRoute"
    }

    fn languages(&self) -> &[Language] {
        KOTLIN_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the Kotlin tree-sitter AST and extracts Spring route annotations.
    ///
    /// Returns `CollectorOutput::default()` for non-Kotlin AST variants so the
    /// collector is safe to register in a mixed-language pipeline.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Only handle the Kotlin variant; skip everything else.
        let tree = match &ctx.ast {
            AstContext::Kotlin { tree } => tree,
            _ => return CollectorOutput::default(),
        };

        let source = ctx.source.as_bytes();
        let root = tree.root_node();
        let mut routes: Vec<SpringRoute> = Vec::new();

        // Walk top-level declarations looking for class_declaration nodes.
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            if child.kind() == "class_declaration" {
                collect_class_routes(&child, source, &mut routes);
            }
        }

        if routes.is_empty() {
            return CollectorOutput::default();
        }

        let mut output = CollectorOutput::default();
        output.annotations.set(&SPRING_ROUTE, &routes);
        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Collects Spring routes from a single `class_declaration` node.
///
/// Checks whether the class has a `@RestController` or `@Controller`
/// annotation. If so, extracts an optional class-level `@RequestMapping`
/// path prefix, then delegates to [`collect_method_routes`] for each
/// method in the class body.
fn collect_class_routes(
    class_node: &tree_sitter::Node<'_>,
    source: &[u8],
    routes: &mut Vec<SpringRoute>,
) {
    // Read modifiers to check for controller annotation and class prefix.
    let mut is_controller = false;
    let mut class_prefix = String::new();

    let mut cursor = class_node.walk();
    for child in class_node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let (ctrl, prefix) = extract_class_annotation_info(&child, source);
            is_controller = ctrl;
            class_prefix = prefix;
        }
    }

    if !is_controller {
        return;
    }

    // Walk into the class_body to find method declarations.
    let mut cursor2 = class_node.walk();
    for child in class_node.children(&mut cursor2) {
        if child.kind() == "class_body" {
            collect_method_routes(&child, source, &class_prefix, routes);
        }
    }
}

/// Returns `(is_controller, class_prefix)` from a `modifiers` node.
///
/// Iterates annotation children of the modifiers block:
/// - `@RestController` / `@Controller` sets `is_controller = true`.
/// - `@RequestMapping("/prefix")` captures the path prefix.
fn extract_class_annotation_info(
    modifiers_node: &tree_sitter::Node<'_>,
    source: &[u8],
) -> (bool, String) {
    let mut is_controller = false;
    let mut prefix = String::new();

    let mut cursor = modifiers_node.walk();
    for ann in modifiers_node.children(&mut cursor) {
        if ann.kind() != "annotation" {
            continue;
        }
        let name = annotation_name(&ann, source);
        match name.as_deref() {
            Some("RestController") | Some("Controller") => {
                is_controller = true;
            }
            Some("RequestMapping") => {
                if let Some(path) = annotation_first_string_arg(&ann, source) {
                    prefix = path;
                }
            }
            _ => {}
        }
    }

    (is_controller, prefix)
}

/// Collects routes from all `function_declaration` nodes inside a `class_body`.
///
/// For each function that has an HTTP-verb mapping annotation, produces a
/// [`SpringRoute`] with the composed path (`class_prefix + method_path`).
fn collect_method_routes(
    class_body: &tree_sitter::Node<'_>,
    source: &[u8],
    class_prefix: &str,
    routes: &mut Vec<SpringRoute>,
) {
    let mut cursor = class_body.walk();
    for child in class_body.children(&mut cursor) {
        if child.kind() == "function_declaration" {
            collect_function_route(&child, source, class_prefix, routes);
        }
    }
}

/// Inspects a single `function_declaration` for HTTP-verb mapping annotations.
///
/// If one is found, creates a [`SpringRoute`] from the annotation's HTTP verb
/// and the composed path (class prefix + method path, if any).
fn collect_function_route(
    func_node: &tree_sitter::Node<'_>,
    source: &[u8],
    class_prefix: &str,
    routes: &mut Vec<SpringRoute>,
) {
    let mut cursor = func_node.walk();
    for child in func_node.children(&mut cursor) {
        if child.kind() != "modifiers" {
            continue;
        }

        let mut ann_cursor = child.walk();
        for ann in child.children(&mut ann_cursor) {
            if ann.kind() != "annotation" {
                continue;
            }
            let name = annotation_name(&ann, source);
            let http_method = match name.as_deref() {
                Some("GetMapping") => "GET",
                Some("PostMapping") => "POST",
                Some("PutMapping") => "PUT",
                Some("DeleteMapping") => "DELETE",
                Some("PatchMapping") => "PATCH",
                Some("RequestMapping") => "GET",
                _ => continue,
            };

            let method_path = annotation_first_string_arg(&ann, source).unwrap_or_default();
            let path = compose_path(class_prefix, &method_path);

            routes.push(SpringRoute {
                method: http_method.to_owned(),
                path,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Node inspection helpers
// ---------------------------------------------------------------------------

/// Extracts the annotation name from an `annotation` node.
///
/// An annotation is either a plain `user_type` (e.g. `@RestController`) or a
/// `constructor_invocation` wrapping a `user_type` (e.g.
/// `@RequestMapping("/path")`). In both cases the first `identifier` child of
/// `user_type` holds the name.
fn annotation_name<'a>(annotation_node: &tree_sitter::Node<'a>, source: &[u8]) -> Option<String> {
    // annotation ::= '@' (user_type | constructor_invocation)
    let mut cursor = annotation_node.walk();
    for child in annotation_node.children(&mut cursor) {
        match child.kind() {
            "user_type" => {
                return identifier_text(&child, source);
            }
            "constructor_invocation" => {
                // constructor_invocation ::= user_type value_arguments
                let mut ci_cursor = child.walk();
                for ci_child in child.children(&mut ci_cursor) {
                    if ci_child.kind() == "user_type" {
                        return identifier_text(&ci_child, source);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns the text of the first `identifier` child of a `user_type` node.
///
/// `user_type` always has at least one `identifier` child (the simple class
/// name), possibly preceded by package-qualified identifiers separated by
/// dots. We want only the last simple name (e.g. `"RestController"` from
/// `org.springframework.RestController`).
fn identifier_text(user_type_node: &tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    // Walk children to find the last identifier — annotation names are typically
    // unqualified at the call site, so there is usually exactly one identifier.
    let mut last_id: Option<String> = None;
    let mut cursor = user_type_node.walk();
    for child in user_type_node.children(&mut cursor) {
        if child.kind() == "identifier" {
            last_id = child.utf8_text(source).ok().map(str::to_owned);
        }
    }
    last_id
}

/// Extracts the first string literal argument from an annotation node.
///
/// Handles annotations with `constructor_invocation`, which has
/// `value_arguments` containing a `value_argument` with a `string_literal`.
/// The `string_content` node inside the literal holds the raw path text
/// (without quotes).
fn annotation_first_string_arg(
    annotation_node: &tree_sitter::Node<'_>,
    source: &[u8],
) -> Option<String> {
    // annotation ::= '@' constructor_invocation
    // constructor_invocation ::= user_type value_arguments
    // value_arguments ::= '(' value_argument (',' value_argument)* ')'
    // value_argument ::= (identifier '=')? expression
    // string_literal ::= '"' string_content '"'

    let mut cursor = annotation_node.walk();
    for child in annotation_node.children(&mut cursor) {
        if child.kind() == "constructor_invocation" {
            let mut ci_cursor = child.walk();
            for ci_child in child.children(&mut ci_cursor) {
                if ci_child.kind() == "value_arguments" {
                    return first_string_in_value_arguments(&ci_child, source);
                }
            }
        }
    }
    None
}

/// Finds the first `string_content` inside a `value_arguments` node.
fn first_string_in_value_arguments(
    value_args: &tree_sitter::Node<'_>,
    source: &[u8],
) -> Option<String> {
    let mut cursor = value_args.walk();
    for arg in value_args.children(&mut cursor) {
        if arg.kind() == "value_argument" {
            if let Some(s) = string_content_in_node(&arg, source) {
                return Some(s);
            }
        }
    }
    None
}

/// Recursively searches `node` for a `string_content` child and returns its text.
fn string_content_in_node(node: &tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "string_content" {
            return child.utf8_text(source).ok().map(str::to_owned);
        }
        if let Some(s) = string_content_in_node(&child, source) {
            return Some(s);
        }
    }
    None
}

/// Composes a class-level prefix and a method-level path into a single URL path.
///
/// Simple concatenation: if the method path is empty, returns the prefix alone.
/// If the prefix is empty, returns the method path alone. Otherwise appends
/// them (e.g. `"/api/users"` + `"/{id}"` → `"/api/users/{id}"`).
fn compose_path(prefix: &str, method_path: &str) -> String {
    match (prefix.is_empty(), method_path.is_empty()) {
        (true, _) => method_path.to_owned(),
        (_, true) => prefix.to_owned(),
        _ => format!("{}{}", prefix, method_path),
    }
}
