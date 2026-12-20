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

/// One entry of a parameter list with its type annotation removed.
/// Each reader of a parameter list matches on this form, so an annotation never changes a class.
pub(super) enum ParameterForm<'t> {
    Plain(Node<'t>),
    Default { name: Node<'t>, value: Node<'t> },
    Splat(Node<'t>),
    KeywordSplat(Node<'t>),
    Separator,
}

fn identifier(node: Node<'_>) -> Option<Node<'_>> {
    named_children(node)
        .into_iter()
        .find(|child| child.kind() == "identifier")
}

pub(super) fn parameter_form(parameter: Node<'_>) -> Option<ParameterForm<'_>> {
    match parameter.kind() {
        "identifier" => Some(ParameterForm::Plain(parameter)),
        "typed_parameter" => named_children(parameter)
            .into_iter()
            .next()
            .and_then(parameter_form),
        "default_parameter" | "typed_default_parameter" => Some(ParameterForm::Default {
            name: parameter.child_by_field_name("name")?,
            value: parameter.child_by_field_name("value")?,
        }),
        "list_splat_pattern" => identifier(parameter).map(ParameterForm::Splat),
        "dictionary_splat_pattern" => identifier(parameter).map(ParameterForm::KeywordSplat),
        "keyword_separator" | "positional_separator" => Some(ParameterForm::Separator),
        _ => None,
    }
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

    pub(super) fn keyword_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.keywords.iter().map(|(name, _)| name.as_str())
    }

    pub(super) fn has_keyword(&self, keyword: &str) -> bool {
        self.keywords.iter().any(|(name, _)| name == keyword)
    }
}
