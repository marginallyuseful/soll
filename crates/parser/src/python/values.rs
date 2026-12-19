use std::iter::Peekable;
use std::str::Chars;

use tree_sitter::Node;

use super::analysis::{Analysis, Binding, ScopeRef};
use super::syntax::{named_children, text, unwrap_parentheses, Args};
use super::{PythonBound, PythonSiteClass};

const MAX_DEPTH: usize = 64;

const COLLECTION_WRAPPERS: &[&str] = &["sorted", "list", "tuple", "set", "frozenset", "reversed"];

impl<'t> Analysis<'t> {
    pub(super) fn const_string(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<String> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "string" => self.string_literal(node),
            "concatenated_string" => named_children(node)
                .into_iter()
                .map(|part| self.string_literal(part))
                .collect(),
            "binary_operator" if self.operator_is(node, "+") => {
                let left =
                    self.const_string(node.child_by_field_name("left")?, chain, depth + 1)?;
                let right =
                    self.const_string(node.child_by_field_name("right")?, chain, depth + 1)?;
                Some(left + &right)
            }
            "identifier" => {
                let rhs = self.single_assignment(node, chain)?;
                self.const_string(rhs.1, &chain[..=rhs.0], depth + 1)
            }
            _ => None,
        }
    }

    pub(super) fn string_literal(&self, node: Node<'t>) -> Option<String> {
        if node.kind() != "string" {
            return None;
        }
        let parts = named_children(node);
        let start = parts.iter().find(|part| part.kind() == "string_start")?;
        let prefix = text(*start, self.source).to_ascii_lowercase();
        let prefix = prefix.trim_end_matches(['"', '\'']);
        if prefix.contains('b') {
            return None;
        }
        let is_raw = prefix.contains('r');
        let mut value = String::new();
        for part in parts {
            match part.kind() {
                "string_start" | "string_end" => {}
                "string_content" => {
                    let raw = text(part, self.source);
                    if raw.contains('{') && prefix.contains('f') {
                        return None;
                    }
                    if is_raw {
                        value.push_str(raw);
                    } else {
                        value.push_str(&unescape(raw)?);
                    }
                }
                _ => return None,
            }
        }
        Some(value)
    }

    pub(super) fn string_prefix(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<String> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        let prefix = match node.kind() {
            "string" => self.interpolated_prefix(node)?,
            "binary_operator" if self.operator_is(node, "+") => {
                let left = node.child_by_field_name("left")?;
                let right = node.child_by_field_name("right")?;
                match self.const_string(left, chain, depth + 1) {
                    Some(literal) => {
                        let rest = self
                            .const_string(right, chain, depth + 1)
                            .or_else(|| self.string_prefix(right, chain, depth + 1))
                            .unwrap_or_default();
                        literal + &rest
                    }
                    None => self.string_prefix(left, chain, depth + 1)?,
                }
            }
            "identifier" => {
                let rhs = self.single_assignment(node, chain)?;
                self.string_prefix(rhs.1, &chain[..=rhs.0], depth + 1)?
            }
            _ => return None,
        };
        (!prefix.is_empty()).then_some(prefix)
    }

    fn interpolated_prefix(&self, node: Node<'t>) -> Option<String> {
        let mut prefix = String::new();
        for part in named_children(node) {
            match part.kind() {
                "string_start" => {
                    let start = text(part, self.source).to_ascii_lowercase();
                    if start.contains('b') || !start.contains('f') {
                        return None;
                    }
                }
                "string_content" => prefix.push_str(&unescape(text(part, self.source))?),
                _ => break,
            }
        }
        Some(prefix)
    }

    pub(super) fn single_assignment(
        &self,
        identifier: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> Option<(usize, Node<'t>)> {
        let name = text(identifier, self.source);
        if self.is_reassigned(name) {
            return None;
        }
        let (depth, bindings) = self.lookup(name, chain)?;
        if let Some(active) = self.active_element(name, bindings) {
            let depth = if active.outer {
                depth.checked_sub(1)?
            } else {
                depth
            };
            return Some((depth, active.element));
        }
        match bindings {
            [Binding::Assign(rhs)] => Some((depth, *rhs)),
            _ => None,
        }
    }

    pub(super) fn is_string_shaped(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "string" | "concatenated_string" => true,
            "binary_operator" => {
                (self.operator_is(node, "+") || self.operator_is(node, "%"))
                    && ["left", "right"].iter().any(|side| {
                        node.child_by_field_name(side)
                            .is_some_and(|operand| self.is_string_shaped(operand, chain, depth + 1))
                    })
            }
            "call" => node
                .child_by_field_name("function")
                .is_some_and(|function| match function.kind() {
                    "attribute" => {
                        self.attribute_is(function, "format")
                            && function
                                .child_by_field_name("object")
                                .is_some_and(|object| {
                                    self.is_string_shaped(object, chain, depth + 1)
                                })
                    }
                    "identifier" => text(function, self.source) == "str",
                    _ => false,
                }),
            "identifier" => self
                .single_assignment(node, chain)
                .is_some_and(|(found_at, value)| {
                    self.is_string_shaped(value, &chain[..=found_at], depth + 1)
                }),
            _ => false,
        }
    }

    pub(super) fn operator_is(&self, node: Node<'t>, operator: &str) -> bool {
        node.child_by_field_name("operator")
            .is_some_and(|found| text(found, self.source) == operator)
    }

    pub(super) fn module_name_class(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
    ) -> PythonSiteClass {
        if let Some(prefix) = self.string_prefix(node, chain, 0) {
            return PythonSiteClass::Bounded(PythonBound::Prefix(prefix));
        }
        if let Some(strings) = self.table_strings(node, chain, 0) {
            return PythonSiteClass::Bounded(PythonBound::Table(strings));
        }
        self.param_class(&[node], chain)
    }

    pub(super) fn table_strings(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<Vec<String>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "subscript" => self.named_table(node.child_by_field_name("value")?, chain),
            "call" => {
                let function = node.child_by_field_name("function")?;
                if function.kind() != "attribute" || !self.attribute_is(function, "get") {
                    return None;
                }
                let mut table = self.named_table(function.child_by_field_name("object")?, chain)?;
                let args = Args::of(node, self.source);
                if args.opaque {
                    return None;
                }
                if let Some(default) = args.get(1, "default").filter(|node| node.kind() != "none") {
                    let default = self.const_string(default, chain, depth + 1)?;
                    if !table.contains(&default) {
                        table.push(default);
                    }
                }
                Some(table)
            }
            "identifier" => {
                let (found_at, bindings) = self.lookup(text(node, self.source), chain)?;
                match bindings {
                    [Binding::Loop(iterable)] => {
                        self.iterable_table(*iterable, &chain[..=found_at], depth + 1)
                    }
                    [Binding::OuterLoop(iterable)] => {
                        self.iterable_table(*iterable, &chain[..found_at], depth + 1)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn iterable_table(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<Vec<String>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "list" | "tuple" | "set" | "dictionary" => literal_table(self, node),
            "identifier" => self.named_table(node, chain),
            "call" => {
                let function = node.child_by_field_name("function")?;
                if function.kind() == "attribute" {
                    let method = text(function.child_by_field_name("attribute")?, self.source);
                    if ["values", "keys", "items"].contains(&method) {
                        return self.named_table(function.child_by_field_name("object")?, chain);
                    }
                    return None;
                }
                if function.kind() == "identifier"
                    && COLLECTION_WRAPPERS.contains(&text(function, self.source))
                {
                    let argument = named_children(node.child_by_field_name("arguments")?)
                        .into_iter()
                        .next()?;
                    return self.iterable_table(argument, chain, depth + 1);
                }
                None
            }
            _ => None,
        }
    }

    fn named_table(&self, node: Node<'t>, chain: &[ScopeRef<'t>]) -> Option<Vec<String>> {
        if node.kind() != "identifier" {
            return None;
        }
        let name = text(node, self.source);
        if self.is_mutated(name) {
            return None;
        }
        let (depth, rhs) = self.single_assignment(node, chain)?;
        if depth != 0 {
            return None;
        }
        literal_table(self, unwrap_parentheses(rhs))
    }

    fn attribute_is(&self, attribute: Node<'t>, name: &str) -> bool {
        attribute
            .child_by_field_name("attribute")
            .is_some_and(|found| text(found, self.source) == name)
    }

    pub(super) fn literal_items(
        &self,
        node: Node<'t>,
        chain: &[ScopeRef<'t>],
        depth: usize,
    ) -> Option<Vec<Node<'t>>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = unwrap_parentheses(node);
        match node.kind() {
            "list" | "tuple" | "set" => Some(named_children(node)),
            "identifier" => {
                let (found_at, rhs) = self.single_assignment(node, chain)?;
                self.literal_items(rhs, &chain[..=found_at], depth + 1)
            }
            _ => None,
        }
    }
}

fn literal_table<'t>(analysis: &Analysis<'t>, node: Node<'t>) -> Option<Vec<String>> {
    if !matches!(node.kind(), "list" | "tuple" | "set" | "dictionary") {
        return None;
    }
    let mut strings = Vec::new();
    collect_literal_strings(analysis, node, &mut strings, 0)?;
    let mut unique = Vec::new();
    for string in strings {
        if !unique.contains(&string) {
            unique.push(string);
        }
    }
    Some(unique)
}

fn collect_literal_strings<'t>(
    analysis: &Analysis<'t>,
    node: Node<'t>,
    strings: &mut Vec<String>,
    depth: usize,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    match node.kind() {
        "string" | "concatenated_string" => {
            let literal = match node.kind() {
                "string" => analysis.string_literal(node)?,
                _ => named_children(node)
                    .into_iter()
                    .map(|part| analysis.string_literal(part))
                    .collect::<Option<String>>()?,
            };
            strings.push(literal);
            Some(())
        }
        "integer" | "float" | "true" | "false" | "none" => Some(()),
        "list" | "tuple" | "set" | "dictionary" | "pair" | "parenthesized_expression" => {
            for child in named_children(node) {
                collect_literal_strings(analysis, child, strings, depth + 1)?;
            }
            Some(())
        }
        _ => None,
    }
}

fn unescape(raw: &str) -> Option<String> {
    let mut value = String::with_capacity(raw.len());
    let mut characters = raw.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\\' {
            value.push(character);
            continue;
        }
        match python_escape(characters.next()?, &mut characters) {
            Escape::Decoded(decoded) => value.push(decoded),
            Escape::LineContinuation => {}
            Escape::Unknown | Escape::Undecodable => return None,
        }
    }
    Some(value)
}

pub(super) enum Escape {
    Decoded(char),
    LineContinuation,
    Unknown,
    Undecodable,
}

pub(super) fn python_escape(escaped: char, rest: &mut Peekable<Chars<'_>>) -> Escape {
    let decoded = match escaped {
        '\n' => return Escape::LineContinuation,
        '\\' | '\'' | '"' => escaped,
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        '0'..='7' => {
            let digits: String = std::iter::once(escaped)
                .chain(std::iter::from_fn(|| rest.next_if(|next| next.is_digit(8))).take(2))
                .collect();
            return code_point(&digits, 8);
        }
        'x' => return hex_escape(rest, 2),
        'u' => return hex_escape(rest, 4),
        'U' => return hex_escape(rest, 8),
        'N' => {
            rest.find(|next| *next == '}');
            return Escape::Undecodable;
        }
        _ => return Escape::Unknown,
    };
    Escape::Decoded(decoded)
}

fn hex_escape(rest: &mut Peekable<Chars<'_>>, length: usize) -> Escape {
    let digits: String = std::iter::from_fn(|| rest.next_if(char::is_ascii_hexdigit))
        .take(length)
        .collect();
    match digits.len() == length {
        true => code_point(&digits, 16),
        false => Escape::Undecodable,
    }
}

fn code_point(digits: &str, radix: u32) -> Escape {
    u32::from_str_radix(digits, radix)
        .ok()
        .and_then(char::from_u32)
        .map_or(Escape::Undecodable, Escape::Decoded)
}
