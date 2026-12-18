use tree_sitter::Node;

use super::syntax::{field_children, named_children, text};

pub(super) struct ImportShape {
    pub(super) module: String,
    pub(super) names: Vec<(String, String)>,
    pub(super) namespace: Option<String>,
}

pub(super) struct EmbeddedImports {
    pub(super) shapes: Vec<ImportShape>,
    pub(super) parses_cleanly: bool,
}

pub(super) fn import_shapes(statement: Node<'_>, source: &str) -> Vec<ImportShape> {
    let names = field_children(statement, "name");
    if statement.kind() == "import_statement" {
        return names
            .into_iter()
            .filter_map(|name| plain_import(name, source))
            .collect();
    }
    let module = match statement.kind() {
        "future_import_statement" => "__future__".to_string(),
        _ => match statement.child_by_field_name("module_name") {
            Some(module) => compact(text(module, source)),
            None => return Vec::new(),
        },
    };
    let bindings = names
        .into_iter()
        .filter_map(|name| from_import_binding(name, source))
        .collect();
    let has_wildcard = named_children(statement)
        .iter()
        .any(|child| child.kind() == "wildcard_import");
    vec![ImportShape {
        module,
        names: bindings,
        namespace: has_wildcard.then(|| "*".to_string()),
    }]
}

pub(super) fn embedded_imports(code: &str) -> EmbeddedImports {
    let mut parser = tree_sitter::Parser::new();
    let tree = parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .ok()
        .and_then(|()| parser.parse(code, None));
    let Some(tree) = tree else {
        return EmbeddedImports {
            shapes: Vec::new(),
            parses_cleanly: false,
        };
    };
    let root = tree.root_node();
    let mut shapes = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                shapes.extend(import_shapes(node, code));
            }
            _ => {
                let mut children = named_children(node);
                children.reverse();
                pending.extend(children);
            }
        }
    }
    EmbeddedImports {
        shapes,
        parses_cleanly: !root.has_error(),
    }
}

fn plain_import(name: Node<'_>, source: &str) -> Option<ImportShape> {
    let (module, bound) = match name.kind() {
        "dotted_name" => {
            let module = compact(text(name, source));
            let first = module.split('.').next().unwrap_or("").to_string();
            (module, first)
        }
        "aliased_import" => (
            compact(text(name.child_by_field_name("name")?, source)),
            text(name.child_by_field_name("alias")?, source).to_string(),
        ),
        _ => return None,
    };
    Some(ImportShape {
        module,
        names: Vec::new(),
        namespace: Some(bound),
    })
}

fn from_import_binding(name: Node<'_>, source: &str) -> Option<(String, String)> {
    match name.kind() {
        "dotted_name" => {
            let imported = compact(text(name, source));
            Some((imported.clone(), imported))
        }
        "aliased_import" => Some((
            compact(text(name.child_by_field_name("name")?, source)),
            text(name.child_by_field_name("alias")?, source).to_string(),
        )),
        _ => None,
    }
}

pub(super) fn compact(raw: &str) -> String {
    raw.split_whitespace().collect()
}
