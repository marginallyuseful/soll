use tree_sitter::Node;

pub(super) fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    &source[node.start_byte()..node.end_byte()]
}

pub(super) fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| child.kind() != "comment")
        .collect()
}

pub(super) fn field_children<'t>(node: Node<'t>, field: &str) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.children_by_field_name(field, &mut cursor).collect()
}

pub(super) fn unwrap_parentheses(node: Node<'_>) -> Node<'_> {
    let mut current = node;
    while current.kind() == "parenthesized_expression" {
        match named_children(current).into_iter().next() {
            Some(inner) => current = inner,
            None => break,
        }
    }
    current
}

pub(super) fn is_comprehension(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
    )
}

pub(super) struct Args<'t> {
    positional: Vec<Node<'t>>,
    keywords: Vec<(String, Node<'t>)>,
    pub(super) opaque: bool,
}

impl<'t> Args<'t> {
    pub(super) fn of(call: Node<'t>, source: &str) -> Self {
        let mut args = Args {
            positional: Vec::new(),
            keywords: Vec::new(),
            opaque: false,
        };
        let Some(list) = call.child_by_field_name("arguments") else {
            return args;
        };
        if list.kind() != "argument_list" {
            args.positional.push(list);
            return args;
        }
        for child in named_children(list) {
            match child.kind() {
                "keyword_argument" => {
                    if let (Some(name), Some(value)) = (
                        child.child_by_field_name("name"),
                        child.child_by_field_name("value"),
                    ) {
                        args.keywords.push((text(name, source).to_string(), value));
                    }
                }
                "list_splat" | "dictionary_splat" => args.opaque = true,
                _ if !args.opaque => args.positional.push(child),
                _ => {}
            }
        }
        args
    }

    pub(super) fn get(&self, index: usize, keyword: &str) -> Option<Node<'t>> {
        self.positional.get(index).copied().or_else(|| {
            self.keywords
                .iter()
                .find(|(name, _)| name == keyword)
                .map(|(_, value)| *value)
        })
    }

    pub(super) fn values(&self) -> impl Iterator<Item = Node<'t>> + '_ {
        self.positional
            .iter()
            .copied()
            .chain(self.keywords.iter().map(|(_, value)| *value))
    }

    pub(super) fn positional_count(&self) -> usize {
        self.positional.len()
    }

    pub(super) fn keyword(&self, keyword: &str) -> Option<Node<'t>> {
        self.keywords
            .iter()
            .find(|(name, _)| name == keyword)
            .map(|(_, value)| *value)
    }

    pub(super) fn has_keyword(&self, keyword: &str) -> bool {
        self.keywords.iter().any(|(name, _)| name == keyword)
    }
}
