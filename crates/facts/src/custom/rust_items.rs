use tree_sitter::Node;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemDecl {
    Defined(String),
    Reexport { name: String, path: Vec<String> },
    Glob(Vec<String>),
}

const DEFINING_KINDS: [&str; 11] = [
    "function_item",
    "struct_item",
    "enum_item",
    "union_item",
    "trait_item",
    "type_item",
    "const_item",
    "static_item",
    "mod_item",
    "macro_definition",
    "function_signature_item",
];

pub fn declared_items(source: &str) -> Vec<ItemDecl> {
    let mut out = Vec::new();
    collect(source, &mut out, 0);
    out
}

fn parse(source: &str) -> Option<tree_sitter::Tree> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .ok()?;
    parser.parse(source, None)
}

fn collect(source: &str, out: &mut Vec<ItemDecl>, level: usize) {
    let Some(tree) = parse(source) else {
        return;
    };
    let mut macros: Vec<String> = Vec::new();
    let mut cursor = tree.root_node().walk();
    for child in tree.root_node().children(&mut cursor) {
        match child.kind() {
            "use_declaration" => {
                if let Some(argument) = child.child_by_field_name("argument") {
                    flatten_at(argument, source, Vec::new(), out, 0);
                }
            }
            "macro_invocation" => {
                let mut inner = child.walk();
                let tree_node = child
                    .children(&mut inner)
                    .find(|node| node.kind() == "token_tree");
                if let (Some(node), true) = (tree_node, level < 4) {
                    if let Some(text) = text_of(node, source) {
                        if let Some(body) = text.get(1..text.len().saturating_sub(1)) {
                            macros.push(body.to_owned());
                        }
                    }
                }
            }
            kind if DEFINING_KINDS.contains(&kind) => {
                if let Some(name) = child
                    .child_by_field_name("name")
                    .and_then(|node| text_of(node, source))
                {
                    out.push(ItemDecl::Defined(name.to_owned()));
                }
            }
            _ => {}
        }
    }
    for body in macros {
        if parse(&body).is_some_and(|tree| !tree.root_node().has_error()) {
            collect(&body, out, level + 1);
        }
    }
}

fn text_of<'s>(node: Node<'_>, source: &'s str) -> Option<&'s str> {
    node.utf8_text(source.as_bytes()).ok()
}

fn split_path(text: &str) -> Vec<String> {
    text.split("::")
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}

const MAX_USE_NESTING: usize = 64;

fn flatten_at(
    node: Node<'_>,
    source: &str,
    prefix: Vec<String>,
    out: &mut Vec<ItemDecl>,
    level: usize,
) {
    if level > MAX_USE_NESTING {
        return;
    }
    match node.kind() {
        "scoped_use_list" => {
            let mut next = prefix;
            if let Some(path) = node
                .child_by_field_name("path")
                .and_then(|path| text_of(path, source))
            {
                next.extend(split_path(path));
            }
            if let Some(list) = node.child_by_field_name("list") {
                flatten_at(list, source, next, out, level + 1);
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                flatten_at(child, source, prefix.clone(), out, level + 1);
            }
        }
        "use_wildcard" => {
            let mut path = prefix;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(text) = text_of(child, source) {
                    path.extend(split_path(text));
                }
            }
            out.push(ItemDecl::Glob(path));
        }
        "use_as_clause" => {
            let path = node
                .child_by_field_name("path")
                .and_then(|path| text_of(path, source));
            let alias = node
                .child_by_field_name("alias")
                .and_then(|alias| text_of(alias, source));
            if let (Some(path), Some(alias)) = (path, alias) {
                if alias != "_" {
                    let full = [prefix, split_path(path)].concat();
                    out.push(ItemDecl::Reexport {
                        name: alias.to_owned(),
                        path: full,
                    });
                }
            }
        }
        _ => {
            if let Some(text) = text_of(node, source) {
                let mut full = prefix;
                full.extend(split_path(text));
                if node.kind() == "self" {
                    full.pop();
                }
                if let Some(name) = full.last().cloned() {
                    out.push(ItemDecl::Reexport { name, path: full });
                }
            }
        }
    }
}
