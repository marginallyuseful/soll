use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use soll_core::{path::normalize_path, vfs::Vfs};
use toml::{Table, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Occurrence {
    Macro,
    Derive,
    Attribute,
}

struct ProvenCrate {
    packages: &'static [&'static str],
    kind: Occurrence,
    names: &'static [&'static str],
}

const PROVEN_NOT_TO_READ_THE_PACKAGE_VERSION: &[ProvenCrate] = &[
    ProvenCrate {
        packages: &["log"],
        kind: Occurrence::Macro,
        names: &[
            "error",
            "warn",
            "info",
            "debug",
            "trace",
            "log",
            "log_enabled",
        ],
    },
    ProvenCrate {
        packages: &["tokio"],
        kind: Occurrence::Macro,
        names: &["select", "join", "try_join", "pin", "task_local"],
    },
    ProvenCrate {
        packages: &["tokio", "tokio-macros"],
        kind: Occurrence::Attribute,
        names: &["main", "test"],
    },
    ProvenCrate {
        packages: &["tokio-test"],
        kind: Occurrence::Macro,
        names: &[
            "assert_ready",
            "assert_ready_ok",
            "assert_ready_err",
            "assert_ready_eq",
            "assert_pending",
            "assert_ok",
            "assert_err",
            "assert_elapsed",
        ],
    },
    ProvenCrate {
        packages: &["pin-project-lite"],
        kind: Occurrence::Macro,
        names: &["pin_project"],
    },
    ProvenCrate {
        packages: &["pin-project"],
        kind: Occurrence::Attribute,
        names: &["pin_project", "pinned_drop"],
    },
    ProvenCrate {
        packages: &["futures-core", "futures-util"],
        kind: Occurrence::Macro,
        names: &["ready"],
    },
    ProvenCrate {
        packages: &["futures-util", "pin-utils"],
        kind: Occurrence::Macro,
        names: &["pin_mut"],
    },
    ProvenCrate {
        packages: &["automod"],
        kind: Occurrence::Macro,
        names: &["dir"],
    },
    ProvenCrate {
        packages: &["clap", "clap_builder"],
        kind: Occurrence::Macro,
        names: &["arg"],
    },
    ProvenCrate {
        packages: &["serde", "serde_derive"],
        kind: Occurrence::Derive,
        names: &["Serialize", "Deserialize"],
    },
    ProvenCrate {
        packages: &["serde", "serde_derive"],
        kind: Occurrence::Attribute,
        names: &["serde"],
    },
];

const STD_MACROS: &[&str] = &[
    "println",
    "print",
    "eprintln",
    "eprint",
    "format",
    "format_args",
    "write",
    "writeln",
    "vec",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "panic",
    "unreachable",
    "unimplemented",
    "todo",
    "matches",
    "concat",
    "stringify",
    "line",
    "column",
    "file",
    "module_path",
    "cfg",
    "compile_error",
    "dbg",
    "thread_local",
    "is_x86_feature_detected",
    "is_aarch64_feature_detected",
    "try",
    "macro_rules",
    "include",
    "include_str",
    "include_bytes",
    "env",
    "option_env",
    "addr_of",
    "addr_of_mut",
    "ready",
    "pin",
];

const STD_DERIVES: &[&str] = &[
    "Debug",
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Hash",
    "Default",
];

const BUILTIN_ATTRIBUTES: &[&str] = &[
    "cfg",
    "cfg_attr",
    "test",
    "ignore",
    "should_panic",
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "derive",
    "inline",
    "cold",
    "doc",
    "must_use",
    "deprecated",
    "path",
    "macro_use",
    "macro_export",
    "repr",
    "no_mangle",
    "link",
    "link_name",
    "link_section",
    "export_name",
    "global_allocator",
    "panic_handler",
    "non_exhaustive",
    "track_caller",
    "target_feature",
    "automatically_derived",
    "used",
    "no_std",
    "no_main",
    "crate_type",
    "crate_name",
    "feature",
    "bench",
    "test_case",
    "proc_macro",
    "proc_macro_derive",
    "proc_macro_attribute",
    "unsafe",
    "rustfmt",
    "clippy",
    "rustdoc",
    "diagnostic",
    "no_implicit_prelude",
    "recursion_limit",
    "type_length_limit",
    "windows_subsystem",
    "optimize",
    "instruction_set",
    "no_builtins",
    "default",
    "coverage",
    "non_exhaustive",
];

const WALKERS: &[&str] = &[
    "read_dir",
    "WalkDir",
    "walkdir",
    "glob",
    "Walk",
    "WalkBuilder",
];

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern", "false",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "static", "struct", "trait", "true", "type", "unsafe", "use", "where", "while",
    "abstract", "become", "box", "do", "final", "gen", "macro", "override", "priv", "try",
    "typeof", "unsized", "virtual", "yield",
];

const SKIPPED_DIRECTORIES: &[&str] = &["target", "node_modules"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionReaders {
    pub own: Option<String>,
    pub workspace: Option<String>,
    pub shared: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Str(String),
    Punct(String),
}

struct Tokens {
    items: Vec<Token>,
    inside_use: Vec<bool>,
    open: Vec<Option<usize>>,
}

impl std::ops::Deref for Tokens {
    type Target = [Token];

    fn deref(&self) -> &[Token] {
        &self.items
    }
}

impl Tokens {
    fn new(items: Vec<Token>) -> Self {
        let mut inside_use = Vec::with_capacity(items.len());
        let mut open = Vec::with_capacity(items.len());
        let mut stack: Vec<usize> = Vec::new();
        let mut in_use = false;
        for (index, token) in items.iter().enumerate() {
            inside_use.push(in_use);
            open.push(stack.last().copied());
            match token {
                Token::Punct(text) if text == ";" => in_use = false,
                Token::Punct(text) if matches!(text.as_str(), "(" | "[" | "{") => stack.push(index),
                Token::Punct(text) if matches!(text.as_str(), ")" | "]" | "}") => {
                    stack.pop();
                }
                Token::Ident(word) if word == "use" => {
                    in_use = !is_punct(items.get(index + 1), "<");
                }
                _ => {}
            }
        }
        Tokens {
            items,
            inside_use,
            open,
        }
    }
}

struct Lexed {
    tokens: Tokens,
    comment_mentions_version: bool,
}

fn lex(text: &str) -> Lexed {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut comment_mentions_version = false;
    let mut index = 0;
    let starts = |index: usize, pattern: &str| {
        pattern
            .chars()
            .enumerate()
            .all(|(offset, expected)| chars.get(index + offset) == Some(&expected))
    };
    while index < chars.len() {
        let current = chars[index];
        if current.is_whitespace() {
            index += 1;
        } else if starts(index, "//") {
            let start = index;
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            let body: String = chars[start..index].iter().collect();
            comment_mentions_version |= body.contains("CARGO_PKG_VERSION");
        } else if starts(index, "/*") {
            let start = index;
            let mut depth = 0;
            while index < chars.len() {
                if starts(index, "/*") {
                    depth += 1;
                    index += 2;
                } else if starts(index, "*/") {
                    depth -= 1;
                    index += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    index += 1;
                }
            }
            let body: String = chars[start..index.min(chars.len())].iter().collect();
            comment_mentions_version |= body.contains("CARGO_PKG_VERSION");
        } else if let Some((body, next)) = string_at(&chars, index) {
            tokens.push(Token::Str(body));
            index = next;
        } else if current == '\'' {
            index = skip_quote(&chars, index);
        } else if current.is_alphabetic() || current == '_' {
            let start = index;
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
            }
            let word: String = chars[start..index].iter().collect();
            let word = if word == "r" && chars.get(index) == Some(&'#') {
                let raw_start = index + 1;
                let mut end = raw_start;
                while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                index = end;
                let raw: String = chars[raw_start..end].iter().collect();
                if KEYWORDS.contains(&raw.as_str()) {
                    format!("r#{raw}")
                } else {
                    raw
                }
            } else {
                word
            };
            tokens.push(Token::Ident(word));
        } else if current.is_ascii_digit() {
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
            }
        } else if starts(index, "::") {
            tokens.push(Token::Punct("::".to_string()));
            index += 2;
        } else if starts(index, "!=") {
            tokens.push(Token::Punct("!=".to_string()));
            index += 2;
        } else {
            tokens.push(Token::Punct(current.to_string()));
            index += 1;
        }
    }
    Lexed {
        tokens: Tokens::new(tokens),
        comment_mentions_version,
    }
}

fn string_at(chars: &[char], index: usize) -> Option<(String, usize)> {
    let mut start = index;
    if chars[start] == 'b' {
        start += 1;
    }
    let raw = chars.get(start) == Some(&'r');
    if raw {
        start += 1;
    }
    let mut hashes = 0;
    if raw {
        while chars.get(start + hashes) == Some(&'#') {
            hashes += 1;
        }
    }
    if chars.get(start + hashes) != Some(&'"') {
        return None;
    }
    let body_start = start + hashes + 1;
    let mut end = body_start;
    if raw {
        let closing: Vec<char> = std::iter::once('"')
            .chain(std::iter::repeat_n('#', hashes))
            .collect();
        while end < chars.len() && chars[end..].len() >= closing.len() {
            if chars[end..end + closing.len()] == closing[..] {
                let body = chars[body_start..end].iter().collect();
                return Some((body, end + closing.len()));
            }
            end += 1;
        }
        return Some((chars[body_start..].iter().collect(), chars.len()));
    }
    while end < chars.len() && chars[end] != '"' {
        end += if chars[end] == '\\' { 2 } else { 1 };
    }
    let body = chars[body_start..end.min(chars.len())].iter().collect();
    Some((body, (end + 1).min(chars.len())))
}

fn skip_quote(chars: &[char], index: usize) -> usize {
    let mut end = index + 1;
    if chars.get(end) == Some(&'\\') {
        end += 2;
        while end < chars.len() && chars[end] != '\'' && end < index + 12 {
            end += 1;
        }
        return (end + 1).min(chars.len());
    }
    if chars.get(end + 1) == Some(&'\'') {
        return end + 2;
    }
    index + 1
}

fn is_punct(token: Option<&Token>, text: &str) -> bool {
    matches!(token, Some(Token::Punct(found)) if found == text)
}

fn ident(token: Option<&Token>) -> Option<&str> {
    match token {
        Some(Token::Ident(name)) => Some(name),
        _ => None,
    }
}

fn group_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (offset, token) in tokens[open..].iter().enumerate() {
        match token {
            Token::Punct(text) if matches!(text.as_str(), "(" | "[" | "{") => depth += 1,
            Token::Punct(text) if matches!(text.as_str(), ")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return open + offset;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn path_at(tokens: &[Token], start: usize) -> (Vec<String>, usize) {
    let mut segments = Vec::new();
    let mut index = start;
    while let Some(name) = ident(tokens.get(index)) {
        segments.push(name.to_string());
        index += 1;
        if is_punct(tokens.get(index), "::") {
            index += 1;
        } else {
            break;
        }
    }
    (segments, index)
}

struct Use {
    kind: Occurrence,
    path: Vec<String>,
}

fn attribute_uses(tokens: &[Token], start: usize, end: usize, uses: &mut Vec<Use>) {
    let (path, after) = path_at(tokens, start);
    let Some(first) = path.first() else {
        return;
    };
    if first == "derive" && is_punct(tokens.get(after), "(") {
        let close = group_end(tokens, after);
        let mut index = after + 1;
        while index < close {
            let (derive, next) = path_at(tokens, index);
            if !derive.is_empty() {
                uses.push(Use {
                    kind: Occurrence::Derive,
                    path: derive,
                });
            }
            index = next.max(index + 1);
        }
        return;
    }
    if first == "cfg_attr" && is_punct(tokens.get(after), "(") {
        let close = group_end(tokens, after).min(end);
        let mut depth = 0;
        let mut index = after + 1;
        while index < close {
            match &tokens[index] {
                Token::Punct(text) if matches!(text.as_str(), "(" | "[" | "{") => depth += 1,
                Token::Punct(text) if matches!(text.as_str(), ")" | "]" | "}") => depth -= 1,
                Token::Punct(text) if text == "," && depth == 0 => {
                    attribute_uses(tokens, index + 1, close, uses);
                }
                _ => {}
            }
            index += 1;
        }
        return;
    }
    let builtin = path.len() == 1
        && (BUILTIN_ATTRIBUTES.contains(&first.as_str()) || first.starts_with("rustc_"));
    let tool = path.len() > 1
        && matches!(
            first.as_str(),
            "rustfmt" | "clippy" | "rustdoc" | "diagnostic"
        );
    if !builtin && !tool {
        uses.push(Use {
            kind: Occurrence::Attribute,
            path,
        });
    }
}

fn collect_uses(tokens: &[Token], defined: &BTreeSet<String>) -> Vec<Use> {
    let mut uses = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct(text) if text == "#" => {
                let mut open = index + 1;
                if is_punct(tokens.get(open), "!") {
                    open += 1;
                }
                if is_punct(tokens.get(open), "[") {
                    attribute_uses(tokens, open + 1, group_end(tokens, open), &mut uses);
                }
            }
            Token::Ident(name)
                if is_punct(tokens.get(index + 1), "!")
                    && matches!(
                        tokens.get(index + 2),
                        Some(Token::Punct(open)) if matches!(open.as_str(), "(" | "[" | "{")
                    )
                    && ident(index.checked_sub(1).and_then(|before| tokens.get(before)))
                        != Some("macro_rules") =>
            {
                let mut path = vec![name.clone()];
                let mut before = index;
                while before >= 2
                    && is_punct(tokens.get(before - 1), "::")
                    && ident(tokens.get(before - 2)).is_some()
                {
                    path.insert(
                        0,
                        ident(tokens.get(before - 2))
                            .unwrap_or_default()
                            .to_string(),
                    );
                    before -= 2;
                }
                let dollar = before >= 1 && is_punct(tokens.get(before - 1), "$");
                let local = defined.contains(name) && path.len() == 1;
                let own_crate = matches!(path[0].as_str(), "crate" | "self" | "super");
                if !dollar && !local && !own_crate {
                    uses.push(Use {
                        kind: Occurrence::Macro,
                        path,
                    });
                }
            }
            _ => {}
        }
    }
    uses
}

fn defined_macros(tokens: &[Token]) -> BTreeSet<String> {
    tokens
        .windows(3)
        .filter_map(|window| match window {
            [Token::Ident(keyword), Token::Punct(bang), Token::Ident(name)]
                if keyword == "macro_rules" && bang == "!" =>
            {
                Some(name.clone())
            }
            _ => None,
        })
        .collect()
}

const FILE_ACCESS: &[&str] = &[
    "include",
    "include_str",
    "include_bytes",
    "read",
    "read_to_string",
    "open",
    "File",
    "fs",
    "Command",
    "metadata",
    "read_dir",
];

const PATTERN_CALLS: &[&str] = &[
    "is_match",
    "matches",
    "contains",
    "starts_with",
    "ends_with",
    "assert",
    "assert_eq",
    "assert_ne",
];

fn file_access_macros(tokens: &[Token]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (index, window) in tokens.windows(3).enumerate() {
        if let [Token::Ident(keyword), Token::Punct(bang), Token::Ident(name)] = window {
            if keyword == "macro_rules" && bang == "!" {
                let end = group_end(tokens, index + 3).min(tokens.len());
                let accesses = tokens[(index + 3).min(end)..end].iter().any(
                    |token| matches!(token, Token::Ident(word) if FILE_ACCESS.contains(&word.as_str())),
                );
                if accesses {
                    found.insert(name.clone());
                }
            }
        }
    }
    found
}

fn enclosing_open(tokens: &Tokens, index: usize) -> Option<usize> {
    tokens.open.get(index).copied().flatten()
}

fn is_data_literal(
    tokens: &Tokens,
    index: usize,
    defined: &BTreeSet<String>,
    file_access: &BTreeSet<String>,
) -> bool {
    let Some(open) = enclosing_open(tokens, index) else {
        return false;
    };
    let Token::Punct(bracket) = &tokens[open] else {
        return false;
    };
    let callee = open.checked_sub(1).and_then(|before| tokens.get(before));
    match (bracket.as_str(), callee) {
        ("[", _) => true,
        ("(", Some(Token::Ident(name))) => PATTERN_CALLS.contains(&name.as_str()),
        ("(", Some(Token::Punct(bang))) if bang == "!" => {
            let name = ident(open.checked_sub(2).and_then(|before| tokens.get(before)));
            name.is_some_and(|name| {
                PATTERN_CALLS.contains(&name)
                    || (defined.contains(name) && !file_access.contains(name))
            })
        }
        ("(", Some(Token::Punct(_)) | None) => true,
        _ => false,
    }
}

pub(crate) fn normalized(name: &str) -> String {
    name.replace('-', "_")
}

fn is_proven(usage: &Use, dependencies: &BTreeSet<String>) -> bool {
    let name = usage.path.last().map(String::as_str).unwrap_or_default();
    let qualifier = (usage.path.len() > 1).then(|| normalized(&usage.path[0]));
    if matches!(qualifier.as_deref(), Some("std" | "core" | "alloc")) {
        return usage.kind == Occurrence::Macro && STD_MACROS.contains(&name);
    }
    if usage.path.len() == 1 {
        match usage.kind {
            Occurrence::Macro if STD_MACROS.contains(&name) => return true,
            Occurrence::Derive if STD_DERIVES.contains(&name) => return true,
            _ => {}
        }
    }
    PROVEN_NOT_TO_READ_THE_PACKAGE_VERSION.iter().any(|entry| {
        entry.kind == usage.kind
            && entry.names.contains(&name)
            && entry.packages.iter().any(|package| {
                dependencies.contains(&normalized(package))
                    && qualifier
                        .as_ref()
                        .is_none_or(|first| first == &normalized(package))
            })
    })
}

fn wildcard_pattern(base: &str) -> Vec<char> {
    let chars: Vec<char> = base.chars().collect();
    let mut pattern = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let close = match chars[index] {
            '[' => Some((']', '?', false)),
            '{' => Some(('}', '*', true)),
            _ => None,
        };
        let group = close.and_then(|(end, stands_for, needs_comma)| {
            let offset = chars[index..].iter().position(|c| *c == end)?;
            let inner = &chars[index + 1..index + offset];
            (!needs_comma || inner.contains(&',')).then_some((index + offset, stands_for))
        });
        match group {
            Some((end, stands_for)) => {
                pattern.push(stands_for);
                index = end + 1;
            }
            None => {
                pattern.push(chars[index]);
                index += 1;
            }
        }
    }
    pattern
}

fn matches_pattern(pattern: &[char], name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let mut reached = vec![false; name.len() + 1];
    reached[0] = true;
    for symbol in pattern {
        let mut next = vec![false; name.len() + 1];
        if *symbol == '*' {
            let mut open = false;
            for (at, slot) in next.iter_mut().enumerate() {
                open |= reached[at];
                *slot = open;
            }
        } else {
            for at in 0..name.len() {
                next[at + 1] = reached[at] && (*symbol == '?' || *symbol == name[at]);
            }
        }
        reached = next;
    }
    reached[name.len()]
}

fn names_by_pattern(value: &str, base: &str) -> Option<(bool, bool)> {
    if !base.contains(['*', '?', '[', '{']) {
        return None;
    }
    let pattern = wildcard_pattern(base);
    let literal = pattern.iter().any(|c| !matches!(c, '*' | '?'));
    if !pattern.iter().any(|c| matches!(c, '*' | '?')) || (!literal && !value.contains("..")) {
        return None;
    }
    Some((
        matches_pattern(&pattern, "Cargo.lock"),
        matches_pattern(&pattern, "Cargo.toml"),
    ))
}

fn string_reader(value: &str) -> Option<(&'static str, bool)> {
    if value.starts_with("CARGO_PKG_VERSION") || value.ends_with("CARGO_PKG_") {
        return Some(("a CARGO_PKG_VERSION variable name", false));
    }
    let base = value.rsplit('/').next().unwrap_or(value);
    let pattern = names_by_pattern(value, base);
    let lock = base == "Cargo.lock" || pattern.is_some_and(|names| names.0);
    let manifest = base == "Cargo.toml" || pattern.is_some_and(|names| names.1);
    if lock || (manifest && value.contains("..")) {
        return Some((
            "a path of the lock file or of a manifest outside the member",
            true,
        ));
    }
    if manifest {
        return Some(("a path that ends in Cargo.toml", false));
    }
    if value == "CARGO" {
        return Some(("the CARGO variable", false));
    }
    None
}

fn inside(path: &Path, member_dir: &Path, member_dirs: &[PathBuf]) -> bool {
    path.starts_with(member_dir)
        && !member_dirs.iter().any(|other| {
            other != member_dir && other.starts_with(member_dir) && path.starts_with(other)
        })
}

fn reads_outside(
    tokens: &[Token],
    file: &Path,
    member_dir: &Path,
    member_dirs: &[PathBuf],
) -> bool {
    let leaves = |literal: &str| {
        literal.contains("..")
            && !inside(
                &normalize_path(&file.parent().unwrap_or(Path::new("")).join(literal)),
                member_dir,
                member_dirs,
            )
    };
    for (index, token) in tokens.iter().enumerate() {
        if let Token::Ident(name) = token {
            if matches!(name.as_str(), "include" | "include_str" | "include_bytes")
                && is_punct(tokens.get(index + 1), "!")
            {
                let end = group_end(tokens, index + 2);
                let leaves_member = tokens[index + 2..end.min(tokens.len())]
                    .iter()
                    .any(|inner| matches!(inner, Token::Str(literal) if leaves(literal)));
                if leaves_member {
                    return true;
                }
            }
            if name == "path"
                && is_punct(tokens.get(index + 1), "=")
                && index >= 1
                && is_punct(tokens.get(index - 1), "[")
                && matches!(tokens.get(index + 2), Some(Token::Str(literal)) if leaves(literal))
            {
                return true;
            }
        }
    }
    false
}

struct WorkspaceNames<'a> {
    members: &'a BTreeSet<String>,
    dependencies: &'a BTreeSet<String>,
    roots: &'a BTreeSet<String>,
    locals: &'a BTreeSet<String>,
    bound: &'a BTreeMap<String, String>,
    names_path: bool,
    lib_unknown: bool,
}

struct SourceReaders {
    own: Option<String>,
    workspace: Option<String>,
}

fn source_readers(
    lexed: &Lexed,
    file: &Path,
    member_dir: &Path,
    member_dirs: &[PathBuf],
    defined: &BTreeSet<String>,
    file_access: &BTreeSet<String>,
    dependencies: &BTreeSet<String>,
) -> SourceReaders {
    let tokens = &lexed.tokens;
    let mut found = SourceReaders {
        own: None,
        workspace: None,
    };
    let shown = file.display();
    if lexed.comment_mentions_version {
        found.own = Some(format!("{shown} mentions CARGO_PKG_VERSION in a comment"));
    }
    let manifest_dir = tokens
        .iter()
        .any(|token| matches!(token, Token::Str(value) if value == "CARGO_MANIFEST_DIR"));
    let metadata_literal = tokens
        .iter()
        .any(|token| matches!(token, Token::Str(value) if value == "metadata"));
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Str(value) => {
                let version_name = value.starts_with("CARGO_PKG_VERSION");
                if !version_name && is_data_literal(tokens, index, defined, file_access) {
                    continue;
                }
                if let Some((reason, workspace)) = string_reader(value) {
                    let reason = format!("{shown} has {reason}");
                    if workspace {
                        found.workspace.get_or_insert_with(|| reason.clone());
                    }
                    found.own.get_or_insert(reason);
                }
            }
            Token::Ident(name) => {
                let next = tokens.get(index + 1);
                let argument = tokens.get(index + 3);
                if matches!(name.as_str(), "env" | "option_env")
                    && is_punct(next, "!")
                    && !matches!(argument, Some(Token::Str(_)))
                {
                    found
                        .own
                        .get_or_insert(format!("{shown} reads a variable with a computed name"));
                }
                let workspace_reason = match name.as_str() {
                    "cargo_metadata" | "MetadataCommand" => Some(("reads cargo metadata", true)),
                    "vars" | "vars_os"
                        if index >= 2
                            && is_punct(tokens.get(index - 1), "::")
                            && ident(tokens.get(index - 2)) == Some("env") =>
                    {
                        Some(("reads all variables", false))
                    }
                    "Command"
                        if is_punct(next, "::")
                            && ident(tokens.get(index + 2)) == Some("new")
                            && tokens[index + 3..group_end(tokens, index + 3).min(tokens.len())]
                                .iter()
                                .any(|inner| {
                                    matches!(inner, Token::Str(value) if matches!(value.as_str(), "cargo" | "rustc" | "CARGO"))
                                }) =>
                    {
                        Some(("runs cargo", metadata_literal))
                    }
                    walker if manifest_dir && WALKERS.contains(&walker) => {
                        Some(("walks the manifest directory", false))
                    }
                    _ => None,
                };
                if let Some((reason, workspace)) = workspace_reason {
                    let reason = format!("{shown} {reason}");
                    if workspace {
                        found.workspace.get_or_insert_with(|| reason.clone());
                    }
                    found.own.get_or_insert(reason);
                }
            }
            Token::Punct(_) => {}
        }
    }
    if reads_outside(tokens, file, member_dir, member_dirs) {
        let reason = format!("{shown} includes a file outside the member");
        found.workspace.get_or_insert_with(|| reason.clone());
        found.own.get_or_insert(reason);
    }
    if found.own.is_none() {
        for usage in collect_uses(tokens, defined) {
            if !is_proven(&usage, dependencies) {
                found.own = Some(format!(
                    "{shown} uses {} that is not proven to leave the package version unread",
                    usage.path.join("::")
                ));
                break;
            }
        }
    }
    found
}

fn member_files(
    vfs: &dyn Vfs,
    dir: &Path,
    member_dirs: &[PathBuf],
    found: &mut Vec<PathBuf>,
    skipped: &mut Vec<PathBuf>,
) {
    let mut entries = match vfs.read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            // A folder that cannot be read may hold a reader of the version.
            if error.kind() != std::io::ErrorKind::NotFound {
                skipped.push(dir.to_path_buf());
            }
            return;
        }
    };
    entries.sort();
    for entry in entries {
        let name = entry
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        if vfs.is_dir(&entry) {
            let nested_package = vfs.is_file(&entry.join("Cargo.toml"));
            let skipped_name =
                name.starts_with('.') || SKIPPED_DIRECTORIES.contains(&name.as_str());
            if nested_package || member_dirs.contains(&entry) {
                continue;
            }
            if skipped_name {
                if name != ".git" && has_rust_file(vfs, &entry) {
                    skipped.push(entry);
                }
            } else {
                member_files(vfs, &entry, member_dirs, found, skipped);
            }
        } else if matches!(
            entry.extension().and_then(|extension| extension.to_str()),
            Some("rs" | "md" | "txt")
        ) {
            found.push(entry);
        }
    }
}

fn has_rust_file(vfs: &dyn Vfs, dir: &Path) -> bool {
    let entries = match vfs.read_dir(dir) {
        Ok(entries) => entries,
        // An unreadable folder may hold a Rust file.
        Err(error) => return error.kind() != std::io::ErrorKind::NotFound,
    };
    entries.iter().any(|entry| {
        if vfs.is_dir(entry) {
            has_rust_file(vfs, entry)
        } else {
            entry.extension().is_some_and(|extension| extension == "rs")
        }
    })
}

const FILE_READ_FUNCTIONS: &[&str] = &[
    "read",
    "read_to_string",
    "read_dir",
    "metadata",
    "symlink_metadata",
    "canonicalize",
    "copy",
    "open",
    "create",
];

fn read_aliases(tokens: &[Token]) -> BTreeSet<String> {
    tokens
        .windows(3)
        .filter_map(|window| match window {
            [Token::Ident(original), Token::Ident(keyword), Token::Ident(alias)]
                if keyword == "as" && FILE_READ_FUNCTIONS.contains(&original.as_str()) =>
            {
                Some(alias.clone())
            }
            _ => None,
        })
        .collect()
}

fn is_read_name(name: &str, aliases: &BTreeSet<String>) -> bool {
    FILE_READ_FUNCTIONS.contains(&name) || aliases.contains(name)
}

fn is_file_read_call(tokens: &[Token], index: usize, aliases: &BTreeSet<String>) -> bool {
    let Some(name) = ident(tokens.get(index)) else {
        return false;
    };
    if !is_read_name(name, aliases)
        || !is_punct(tokens.get(index + 1), "(")
        || is_punct(tokens.get(index + 2), ")")
    {
        return false;
    }
    let before = index.checked_sub(1).and_then(|before| tokens.get(before));
    if matches!(before, Some(Token::Ident(word)) if word == "fn") {
        return false;
    }
    !is_method_dot(tokens, index) || name == "open"
}

fn is_inside_use(tokens: &Tokens, index: usize) -> bool {
    tokens.inside_use.get(index).copied().unwrap_or(false)
}

fn is_item_keyword(word: &str) -> bool {
    matches!(
        word,
        "fn" | "struct" | "enum" | "mod" | "trait" | "type" | "const" | "static"
    )
}

fn is_raw_const(tokens: &[Token], index: usize) -> bool {
    index >= 3
        && ident(tokens.get(index - 1)) == Some("const")
        && ident(tokens.get(index - 2)) == Some("raw")
        && is_punct(tokens.get(index - 3), "&")
}

fn is_method_dot(tokens: &[Token], index: usize) -> bool {
    index >= 1
        && is_punct(tokens.get(index - 1), ".")
        && !(index >= 2 && is_punct(tokens.get(index - 2), "."))
}

fn is_file_read_reference(tokens: &Tokens, index: usize, aliases: &BTreeSet<String>) -> bool {
    let Some(name) = ident(tokens.get(index)) else {
        return false;
    };
    let owner = (index >= 2 && is_punct(tokens.get(index - 1), "::"))
        .then(|| ident(tokens.get(index - 2)))
        .flatten();
    is_read_name(name, aliases)
        && !is_punct(tokens.get(index + 1), "(")
        && matches!(owner, Some("fs" | "io" | "File" | "OpenOptions"))
        && !is_inside_use(tokens, index)
}

fn single_literal(tokens: &[Token], open: usize) -> Option<&str> {
    match (tokens.get(open + 1), tokens.get(open + 2)) {
        (Some(Token::Str(literal)), Some(Token::Punct(close)))
            if matches!(close.as_str(), ")" | "," | "]" | "}") =>
        {
            Some(literal)
        }
        _ => None,
    }
}

struct UseLeaf {
    path: Vec<String>,
    alias: Option<String>,
    glob: bool,
}

fn parse_use_tree(
    tokens: &[Token],
    index: &mut usize,
    end: usize,
    prefix: Vec<String>,
    leaves: &mut Vec<UseLeaf>,
) -> bool {
    let mut path = prefix;
    if is_punct(tokens.get(*index), "::") {
        *index += 1;
    }
    loop {
        if *index >= end {
            return false;
        }
        if is_punct(tokens.get(*index), "$") && ident(tokens.get(*index + 1)) == Some("crate") {
            *index += 1;
        }
        match &tokens[*index] {
            Token::Ident(name) if name != "as" => {
                path.push(name.clone());
                *index += 1;
                if is_punct(tokens.get(*index), "::") {
                    *index += 1;
                    continue;
                }
                let mut alias = None;
                if ident(tokens.get(*index)) == Some("as") {
                    let Some(name) = ident(tokens.get(*index + 1)) else {
                        return false;
                    };
                    alias = Some(name.to_string());
                    *index += 2;
                }
                leaves.push(UseLeaf {
                    path,
                    alias,
                    glob: false,
                });
                return true;
            }
            Token::Punct(text) if text == "*" => {
                *index += 1;
                leaves.push(UseLeaf {
                    path,
                    alias: None,
                    glob: true,
                });
                return true;
            }
            Token::Punct(text) if text == "{" => {
                let close = group_end(tokens, *index);
                if close >= end {
                    return false;
                }
                *index += 1;
                while *index < close {
                    if !parse_use_tree(tokens, index, close, path.clone(), leaves) {
                        return false;
                    }
                    if is_punct(tokens.get(*index), ",") {
                        *index += 1;
                    } else {
                        break;
                    }
                }
                if *index != close {
                    return false;
                }
                *index = close + 1;
                return true;
            }
            _ => return false,
        }
    }
}

const FILE_MODULES: &[&str] = &["fs", "io", "File", "OpenOptions"];

fn is_file_path(path: &[String]) -> bool {
    let Some(root) = path.first() else {
        return false;
    };
    if matches!(root.as_str(), "crate" | "self" | "super") {
        return false;
    }
    path.iter()
        .any(|segment| FILE_MODULES.contains(&segment.as_str()))
        || path
            .last()
            .is_some_and(|last| FILE_READ_FUNCTIONS.contains(&last.as_str()))
}

const STD_NAMES_WITHOUT_FILE_ACCESS: &[&str] = &["SeekFrom", "ErrorKind", "Error", "Result"];

fn cannot_read_a_file(path: &[String]) -> bool {
    matches!(path, [root, module, name]
        if root == "std"
            && module == "io"
            && STD_NAMES_WITHOUT_FILE_ACCESS.contains(&name.as_str()))
}

#[derive(Default)]
struct Scopes {
    names: BTreeMap<String, BTreeSet<Option<usize>>>,
    glob: bool,
}

impl Scopes {
    fn hides(&self, tokens: &Tokens, index: usize, name: &str) -> bool {
        let Some(places) = self.names.get(name) else {
            return false;
        };
        let mut cursor = enclosing_open(tokens, index);
        loop {
            if places.contains(&cursor) {
                return true;
            }
            let Some(open) = cursor else {
                return false;
            };
            if is_module_open(tokens, open) {
                return false;
            }
            cursor = enclosing_open(tokens, open);
        }
    }
}

fn is_module_open(tokens: &[Token], open: usize) -> bool {
    open >= 2
        && is_punct(tokens.get(open), "{")
        && ident(tokens.get(open - 1)).is_some()
        && ident(tokens.get(open - 2)) == Some("mod")
}

#[derive(Default)]
struct UseNames {
    bound: BTreeMap<String, String>,
    unresolved: bool,
    exported: bool,
    scopes: Scopes,
}

fn is_public_use(tokens: &[Token], index: usize) -> bool {
    match index.checked_sub(1).and_then(|before| tokens.get(before)) {
        Some(Token::Ident(word)) => word == "pub",
        Some(Token::Punct(close)) if close == ")" => tokens[..index - 1]
            .iter()
            .rposition(|token| is_punct(Some(token), "("))
            .is_some_and(|open| {
                ident(open.checked_sub(1).and_then(|b| tokens.get(b))) == Some("pub")
            }),
        _ => false,
    }
}

fn is_use_start(tokens: &[Token], index: usize) -> bool {
    if ident(tokens.get(index)) != Some("use") || is_punct(tokens.get(index + 1), "<") {
        return false;
    }
    match index.checked_sub(1).and_then(|before| tokens.get(before)) {
        None => true,
        Some(Token::Ident(word)) => word == "pub",
        Some(Token::Punct(text)) => matches!(text.as_str(), ";" | "{" | "}" | "]" | ")"),
        Some(Token::Str(_)) => false,
    }
}

fn use_names(tokens: &Tokens) -> UseNames {
    let mut names = UseNames::default();
    for (index, window) in tokens.windows(2).enumerate() {
        if let [Token::Ident(keyword), Token::Ident(name)] = window {
            if matches!(keyword.as_str(), "mod" | "enum") {
                names
                    .scopes
                    .names
                    .entry(normalized(name))
                    .or_default()
                    .insert(enclosing_open(tokens, index));
            }
        }
    }
    for index in 0..tokens.len() {
        if !is_use_start(tokens, index) {
            continue;
        }
        let end = tokens[index..]
            .iter()
            .position(|token| is_punct(Some(token), ";"))
            .map_or(tokens.len(), |offset| index + offset);
        let public = is_public_use(tokens, index);
        let mut leaves = Vec::new();
        let mut cursor = index + 1;
        if !parse_use_tree(tokens, &mut cursor, end, Vec::new(), &mut leaves) || cursor != end {
            names.unresolved = true;
            continue;
        }
        for mut leaf in leaves {
            if leaf.path.len() > 1 && leaf.path.last().is_some_and(|last| last == "self") {
                leaf.path.pop();
            }
            if leaf.glob {
                names.scopes.glob = true;
            } else if let Some(bound) = leaf.alias.clone().or_else(|| leaf.path.last().cloned()) {
                names
                    .scopes
                    .names
                    .entry(normalized(&bound))
                    .or_default()
                    .insert(enclosing_open(tokens, index));
            }
            if leaf.glob {
                let module = leaf
                    .path
                    .last()
                    .is_some_and(|last| matches!(last.as_str(), "fs" | "io"));
                if module && is_file_path(&leaf.path) {
                    names.unresolved = true;
                }
                continue;
            }
            if !is_file_path(&leaf.path) {
                continue;
            }
            names.exported |= public && !cannot_read_a_file(&leaf.path);
            let original = leaf.path.last().cloned().unwrap_or_default();
            let bound = leaf.alias.unwrap_or_else(|| original.clone());
            if bound != "_" {
                names.bound.insert(bound, original);
            }
        }
    }
    names
}

fn skip_generics(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (offset, token) in tokens[open..].iter().enumerate() {
        match token {
            Token::Punct(text) if text == "<" => depth += 1,
            Token::Punct(text) if text == ">" => {
                depth -= 1;
                if depth == 0 {
                    return open + offset + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn mentions_unresolved_file_name(tokens: &Tokens, bound: &BTreeMap<String, String>) -> bool {
    for (index, token) in tokens.iter().enumerate() {
        let Token::Ident(name) = token else {
            continue;
        };
        let Some(original) = bound.get(name) else {
            continue;
        };
        let declared = is_method_dot(tokens, index)
            || (matches!(
                index.checked_sub(1).and_then(|before| tokens.get(before)),
                Some(Token::Ident(word)) if is_item_keyword(word)
            ) && !is_raw_const(tokens, index));
        if declared || is_inside_use(tokens, index) {
            continue;
        }
        let (segments, mut after) = path_at(tokens, index);
        if after > 0 && is_punct(tokens.get(after - 1), "::") {
            if is_punct(tokens.get(after), "<") {
                after = skip_generics(tokens, after);
            } else {
                continue;
            }
        }
        let last = if segments.len() > 1 {
            segments.last().unwrap_or(original)
        } else {
            original
        };
        if is_punct(tokens.get(after), "(") {
            let reads = FILE_READ_FUNCTIONS.contains(&last.as_str());
            if reads
                && !is_punct(tokens.get(after + 1), ")")
                && single_literal(tokens, after).is_none()
            {
                return true;
            }
            continue;
        }
        let module = segments.len() == 1 && matches!(original.as_str(), "fs" | "io");
        let value = last
            .chars()
            .next()
            .is_some_and(|first| !first.is_uppercase());
        if value && !module {
            return true;
        }
    }
    false
}

const FILE_TYPES: &[&str] = &["File", "OpenOptions"];

fn file_mention(
    tokens: &Tokens,
    index: usize,
    bound: &BTreeMap<String, String>,
) -> Option<(Vec<String>, usize)> {
    let before = index.checked_sub(1).and_then(|before| tokens.get(before));
    if is_punct(before, "::") || is_method_dot(tokens, index) || is_inside_use(tokens, index) {
        return None;
    }
    if matches!(before, Some(Token::Ident(word)) if matches!(
        word.as_str(),
        "fn" | "let" | "mut" | "struct" | "enum" | "mod" | "trait" | "type" | "const" | "static" | "as"
    )) && !is_raw_const(tokens, index)
    {
        return None;
    }
    let (segments, after) = path_at(tokens, index);
    let first = segments.first()?;
    let imported = bound
        .get(first)
        .is_some_and(|original| matches!(original.as_str(), "fs" | "File" | "OpenOptions"));
    let qualified = segments.len() > 1
        && !matches!(first.as_str(), "crate" | "self" | "super" | "Self")
        && segments
            .iter()
            .any(|segment| matches!(segment.as_str(), "fs" | "File" | "OpenOptions"));
    (imported || qualified).then_some((segments, after))
}

fn is_plain_file_type(segments: &[String], bound: &BTreeMap<String, String>) -> bool {
    let Some(last) = segments.last() else {
        return false;
    };
    if segments.len() == 1 {
        bound
            .get(last)
            .is_some_and(|original| FILE_TYPES.contains(&original.as_str()))
    } else {
        FILE_TYPES.contains(&last.as_str())
    }
}

fn is_type_position(tokens: &[Token], start: usize, after: usize) -> bool {
    let closes = match tokens.get(after) {
        Some(Token::Punct(text)) => matches!(text.as_str(), "," | ")" | ">" | ";" | "{" | "}"),
        Some(Token::Ident(word)) => word == "where",
        _ => false,
    };
    if !closes {
        return false;
    }
    let mut position = start;
    loop {
        let Some(before) = position
            .checked_sub(1)
            .and_then(|before| tokens.get(before))
        else {
            return false;
        };
        match before {
            Token::Punct(text) if matches!(text.as_str(), "&" | "&&" | "*") => position -= 1,
            Token::Ident(word) if matches!(word.as_str(), "mut" | "const" | "dyn" | "impl") => {
                position -= 1
            }
            Token::Punct(text) if text == "<" => {
                if position < 2 || ident(tokens.get(position - 2)).is_none() {
                    return false;
                }
                position -= 2;
                while position >= 2
                    && is_punct(tokens.get(position - 1), "::")
                    && ident(tokens.get(position - 2)).is_some()
                {
                    position -= 2;
                }
            }
            Token::Punct(text) if text == ">" => {
                return position >= 2 && is_punct(tokens.get(position - 2), "-");
            }
            Token::Punct(text) => return text == ":",
            _ => return false,
        }
    }
}

fn alias_bodies(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut bodies = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !matches!(token, Token::Ident(word) if word == "type") {
            continue;
        }
        let end = tokens[index..]
            .iter()
            .position(|token| is_punct(Some(token), ";"))
            .map_or(tokens.len(), |offset| index + offset);
        if let Some(equals) = tokens[index..end]
            .iter()
            .position(|token| is_punct(Some(token), "="))
        {
            bodies.push((index + equals + 1, end));
        }
    }
    bodies
}

fn mentions_file_api(tokens: &Tokens, bound: &BTreeMap<String, String>) -> bool {
    let bodies = alias_bodies(tokens);
    tokens.iter().enumerate().any(|(index, token)| {
        if !matches!(token, Token::Ident(_)) {
            return false;
        }
        let Some((segments, after)) = file_mention(tokens, index, bound) else {
            return false;
        };
        let before = bodies.partition_point(|(start, _)| *start <= index);
        if before > 0 && index < bodies[before - 1].1 {
            return true;
        }
        if is_punct(tokens.get(after), "(") {
            return single_literal(tokens, after).is_none();
        }
        !(is_plain_file_type(&segments, bound) && is_type_position(tokens, index, after))
    })
}

fn exports_file_type_alias(tokens: &Tokens, bound: &BTreeMap<String, String>) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        if !matches!(token, Token::Ident(word) if word == "type") {
            return false;
        }
        let public = index >= 1 && is_public_use(tokens, index);
        let end = tokens[index..]
            .iter()
            .position(|token| is_punct(Some(token), ";"))
            .map_or(tokens.len(), |offset| index + offset);
        let Some(equals) = tokens[index..end]
            .iter()
            .position(|token| is_punct(Some(token), "="))
        else {
            return false;
        };
        public && (index + equals + 1..end).any(|at| file_mention(tokens, at, bound).is_some())
    })
}

fn module_candidates(file: &Path, name: &str) -> Vec<PathBuf> {
    let parent = file.parent().unwrap_or(Path::new(""));
    let mut dirs = vec![parent.to_path_buf()];
    if let Some(stem) = file.file_stem() {
        dirs.push(parent.join(stem));
    }
    dirs.iter()
        .flat_map(|dir| {
            [
                dir.join(format!("{name}.rs")),
                dir.join(name).join("mod.rs"),
            ]
        })
        .collect()
}

const NOT_EXTERNAL_ROOTS: &[&str] = &["std", "core", "alloc", "crate", "self", "super", "Self"];

#[derive(Default)]
struct ExternalImports {
    bound: BTreeMap<String, Vec<String>>,
    roots: BTreeSet<String>,
    glob: bool,
}

fn local_names(tokens: &[Token]) -> BTreeSet<String> {
    tokens
        .windows(2)
        .filter_map(|window| match window {
            [Token::Ident(keyword), Token::Ident(name)]
                if matches!(keyword.as_str(), "mod" | "enum") =>
            {
                Some(normalized(name))
            }
            _ => None,
        })
        .collect()
}

fn is_external_root(root: &str, members: &BTreeSet<String>, local: &BTreeSet<String>) -> bool {
    let root = normalized(root);
    !NOT_EXTERNAL_ROOTS.contains(&root.as_str())
        && !members.contains(&root)
        && !local.contains(&root)
}

fn is_proven_name(root: &str, name: &str, dependencies: &BTreeSet<String>) -> bool {
    let root = normalized(root);
    PROVEN_NOT_TO_READ_THE_PACKAGE_VERSION.iter().any(|entry| {
        entry.names.contains(&name)
            && entry.packages.iter().any(|package| {
                normalized(package) == root && dependencies.contains(&normalized(package))
            })
    })
}

const PATH_NAMING_IDENTS: &[&str] = &[
    "current_dir",
    "current_exe",
    "include_str",
    "include_bytes",
    "option_env",
    "read_dir",
];

fn is_name_fragment(value: &str) -> bool {
    value.len() >= 2 && ("Cargo".starts_with(value) || value.contains("argo"))
}

fn names_a_path(tokens: &[Token], members: &BTreeSet<String>, own: &str) -> bool {
    let process = tokens
        .iter()
        .any(|token| matches!(token, Token::Ident(name) if name == "process"));
    tokens.iter().enumerate().any(|(index, token)| {
        let before = index.checked_sub(1).and_then(|before| tokens.get(before));
        let next = tokens.get(index + 1);
        match token {
            Token::Str(value) => {
                is_name_fragment(value)
                    || value.contains("Cargo")
                    || matches!(value.as_str(), "CARGO_MANIFEST_DIR" | "CARGO_WORKSPACE_DIR")
                    || value.ends_with(".toml")
                    || value.ends_with(".lock")
            }
            Token::Ident(name) => {
                let cargo_name = matches!(tokens.get(index + 3), Some(Token::Str(value)) if value.starts_with("CARGO_PKG_"));
                PATH_NAMING_IDENTS.contains(&name.as_str())
                    || WALKERS.contains(&name.as_str())
                    || (name == "Command" && process)
                    || (matches!(name.as_str(), "args" | "args_os")
                        && is_punct(before, "::")
                        && is_punct(next, "("))
                    || (name == "env" && is_punct(next, "!") && !cargo_name)
                    || (name == "env" && is_punct(next, "::"))
                    || (name == "file" && is_punct(next, "!"))
                    || (matches!(name.as_str(), "var" | "var_os" | "vars" | "vars_os")
                        && is_punct(next, "(")
                        && !(is_punct(before, "::")
                            && matches!(tokens.get(index + 2), Some(Token::Str(value)) if value.starts_with("CARGO_PKG_"))))
                    || (members.contains(&normalized(name))
                        && normalized(name) != own
                        && is_punct(next, "::")
                        && !is_punct(before, "::")
                        && !is_punct(before, "."))
            }
            Token::Punct(_) => false,
        }
    })
}

fn external_imports(
    tokens: &[Token],
    members: &BTreeSet<String>,
    local: &BTreeSet<String>,
    dependencies: &BTreeSet<String>,
) -> ExternalImports {
    let mut found = ExternalImports::default();
    for index in 0..tokens.len() {
        if !is_use_start(tokens, index) {
            continue;
        }
        let end = tokens[index..]
            .iter()
            .position(|token| is_punct(Some(token), ";"))
            .map_or(tokens.len(), |offset| index + offset);
        let mut leaves = Vec::new();
        let mut cursor = index + 1;
        if !parse_use_tree(tokens, &mut cursor, end, Vec::new(), &mut leaves) || cursor != end {
            continue;
        }
        for mut leaf in leaves {
            if leaf.path.len() > 1 && leaf.path.last().is_some_and(|last| last == "self") {
                leaf.path.pop();
            }
            let Some(root) = leaf.path.first() else {
                continue;
            };
            if !is_external_root(root, members, local) {
                continue;
            }
            if leaf.glob {
                found.glob = true;
                continue;
            }
            let original = leaf.path.last().cloned().unwrap_or_default();
            if leaf.path.len() > 1 && is_proven_name(root, &original, dependencies) {
                continue;
            }
            let bound = leaf.alias.unwrap_or_else(|| original.clone());
            if leaf.path.len() == 1 {
                found.roots.insert(bound);
            } else if bound == "_" {
                let key = format!("_{}", found.bound.len());
                found.bound.insert(key, leaf.path);
            } else {
                found.bound.insert(bound, leaf.path);
            }
        }
    }
    found
}

fn is_primitive_root(name: &str) -> bool {
    matches!(
        name,
        "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    )
}

fn is_path_start(tokens: &[Token], index: usize) -> bool {
    !(index >= 2
        && is_punct(tokens.get(index - 1), "::")
        && matches!(tokens.get(index - 2), Some(Token::Ident(_))))
}

fn is_leading_separator(tokens: &[Token], index: usize) -> bool {
    index >= 1
        && is_punct(tokens.get(index - 1), "::")
        && !matches!(
            index.checked_sub(2).and_then(|b| tokens.get(b)),
            Some(Token::Ident(_))
        )
}

fn external_function_reference(
    tokens: &Tokens,
    imports: &ExternalImports,
    scopes: &Scopes,
    workspace: &WorkspaceNames,
) -> Option<String> {
    let WorkspaceNames {
        members,
        dependencies,
        roots,
        locals,
        names_path,
        lib_unknown,
        ..
    } = *workspace;
    if imports.glob && names_path {
        return Some("imports all names of a crate that is not part of the workspace".to_string());
    }
    for (bound, path) in &imports.bound {
        let value = bound
            .chars()
            .next()
            .is_some_and(|first| first.is_lowercase());
        if !value && names_path {
            return Some(format!(
                "imports {} from a crate that is not part of the workspace",
                path.join("::")
            ));
        }
    }
    for (index, token) in tokens.iter().enumerate() {
        let Token::Ident(name) = token else {
            continue;
        };
        let before = index.checked_sub(1).and_then(|before| tokens.get(before));
        let declared = matches!(before, Some(Token::Ident(word)) if is_item_keyword(word))
            && !is_raw_const(tokens, index);
        if is_method_dot(tokens, index) || declared || is_inside_use(tokens, index) {
            continue;
        }
        let imported = imports.bound.contains_key(name);
        let separated = is_punct(tokens.get(index + 1), "::");
        let leading = is_leading_separator(tokens, index);
        let root = normalized(name);
        let hidden =
            || scopes.hides(tokens, index, &root) || (scopes.glob && locals.contains(&root));
        let known_root = roots.contains(&root)
            && (leading || is_external_root(name, members, &BTreeSet::new()) && !hidden());
        let unknown_root = lib_unknown
            && separated
            && is_path_start(tokens, index)
            && name.chars().next().is_some_and(char::is_lowercase)
            && !is_primitive_root(name)
            && is_external_root(name, members, &BTreeSet::new())
            && (leading || !hidden())
            && !roots.contains(&root);
        let qualified = separated && (imports.roots.contains(name) || known_root || unknown_root);
        if !imported && !qualified {
            continue;
        }
        let (segments, after) = path_at(tokens, index);
        if is_punct(tokens.get(after), "!") {
            continue;
        }
        if qualified {
            let last = segments.last().map_or("", String::as_str);
            if is_proven_name(name, last, dependencies) {
                continue;
            }
        }
        let literal_call =
            is_punct(tokens.get(after), "(") && single_literal(tokens, after).is_some();
        let without_argument =
            is_punct(tokens.get(after), "(") && is_punct(tokens.get(after + 1), ")");
        if !literal_call && (names_path || without_argument) {
            return Some(format!(
                "passes or calls {} of a crate that is not part of the workspace",
                segments.join("::")
            ));
        }
    }
    None
}

fn unproven_reference(
    tokens: &Tokens,
    file: &Path,
    member_dir: &Path,
    member_dirs: &[PathBuf],
    scanned: &BTreeSet<PathBuf>,
    names: &UseNames,
    workspace: &WorkspaceNames,
) -> Option<String> {
    let bound = workspace.bound;
    let shown = file.display();
    let parent = file.parent().unwrap_or(Path::new(""));
    let resolve = |literal: &str| normalize_path(&parent.join(literal));
    let mut last_path_attribute = None;
    let aliases = read_aliases(tokens);
    for (index, token) in tokens.iter().enumerate() {
        let Token::Ident(name) = token else {
            continue;
        };
        let before = index.checked_sub(1).and_then(|before| tokens.get(before));
        if name == "path"
            && is_punct(tokens.get(index + 1), "=")
            && matches!(before, Some(Token::Punct(open)) if matches!(open.as_str(), "[" | "," | "("))
        {
            last_path_attribute = Some(index);
            match tokens.get(index + 2) {
                Some(Token::Str(literal)) if scanned.contains(&resolve(literal)) => {}
                _ => {
                    return Some(format!(
                        "{shown} has a path attribute to a file that the scan did not read"
                    ))
                }
            }
        }
        if name == "mod"
            && matches!(tokens.get(index + 1), Some(Token::Ident(_)))
            && is_punct(tokens.get(index + 2), ";")
            && last_path_attribute.is_none_or(|attribute| index - attribute > 12)
        {
            let module = ident(tokens.get(index + 1)).unwrap_or_default();
            let found = module_candidates(file, module)
                .iter()
                .any(|candidate| scanned.contains(&normalize_path(candidate)));
            if !found {
                return Some(format!(
                    "{shown} declares mod {module} in a file that the scan did not read"
                ));
            }
        }
        if matches!(name.as_str(), "include" | "include_str" | "include_bytes")
            && is_punct(tokens.get(index + 1), "!")
        {
            let resolved = single_literal(tokens, index + 2).map(resolve);
            let proven = resolved.is_some_and(|target| {
                if name == "include" {
                    scanned.contains(&target)
                        && target
                            .extension()
                            .is_some_and(|extension| extension == "rs")
                } else {
                    inside(&target, member_dir, member_dirs)
                }
            });
            if !proven {
                return Some(format!(
                    "{shown} includes a file that the scan did not read"
                ));
            }
        }
        if (is_file_read_call(tokens, index, &aliases)
            && single_literal(tokens, index + 1).is_none())
            || is_file_read_reference(tokens, index, &aliases)
        {
            return Some(format!(
                "{shown} reads a file with a path that the scan cannot resolve"
            ));
        }
    }
    if names.unresolved {
        return Some(format!(
            "{shown} imports a name that the scan cannot resolve from a file module"
        ));
    }
    if mentions_unresolved_file_name(tokens, bound) {
        return Some(format!(
            "{shown} uses an imported file name other than in a call with a literal path"
        ));
    }
    if mentions_file_api(tokens, bound) {
        return Some(format!(
            "{shown} mentions a file type or module other than in a call with a literal path or in the type of a parameter, a field or a return value"
        ));
    }
    let local = local_names(tokens);
    let imports = external_imports(tokens, workspace.members, &local, workspace.dependencies);
    external_function_reference(tokens, &imports, &names.scopes, workspace)
        .map(|reason| format!("{shown} {reason}"))
}

fn unread_target(
    vfs: &dyn Vfs,
    manifest: &Table,
    member_dir: &Path,
    scanned: &BTreeSet<PathBuf>,
) -> Option<String> {
    let mut paths: Vec<&str> = Vec::new();
    paths.extend(
        manifest
            .get("lib")
            .and_then(|lib| lib.get("path"))
            .and_then(Value::as_str),
    );
    for kind in ["bin", "test", "bench", "example"] {
        for target in manifest
            .get(kind)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            paths.extend(target.get("path").and_then(Value::as_str));
        }
    }
    paths.into_iter().find_map(|path| {
        let resolved = normalize_path(&member_dir.join(path));
        (!scanned.contains(&resolved) || !vfs.is_file(&resolved))
            .then(|| format!("the target path {path} is a file that the scan did not read"))
    })
}

struct DependencyNames {
    packages: BTreeSet<String>,
    roots: BTreeSet<String>,
    lib_unknown: bool,
}

fn dependency_names(
    manifest: &Table,
    workspace_dependencies: &Table,
    members: &BTreeSet<String>,
) -> DependencyNames {
    let mut names = DependencyNames {
        packages: BTreeSet::new(),
        roots: BTreeSet::new(),
        lib_unknown: false,
    };
    let mut tables: Vec<&Table> = Vec::new();
    for key in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "dev_dependencies",
        "build_dependencies",
    ] {
        tables.extend(manifest.get(key).and_then(Value::as_table));
    }
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        for target in targets.values().filter_map(Value::as_table) {
            for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
                tables.extend(target.get(key).and_then(Value::as_table));
            }
        }
    }
    for table in tables {
        for (key, value) in table {
            let renamed = value.get("package").and_then(Value::as_str).or_else(|| {
                let inherits = value.get("workspace").and_then(Value::as_bool) == Some(true);
                inherits
                    .then(|| workspace_dependencies.get(key))
                    .flatten()
                    .and_then(|shared| shared.get("package"))
                    .and_then(Value::as_str)
            });
            names.packages.insert(normalized(renamed.unwrap_or(key)));
            names.roots.insert(normalized(key));
            names.lib_unknown |= renamed.is_none() && !members.contains(&normalized(key));
        }
    }
    names
}

pub fn version_readers(
    vfs: &dyn Vfs,
    member_dir: &Path,
    member_dirs: &[PathBuf],
    manifest: &Table,
    workspace_dependencies: &Table,
    members: &BTreeSet<String>,
) -> VersionReaders {
    let mut readers = VersionReaders::default();
    let build = manifest
        .get("package")
        .and_then(|package| package.get("build"));
    let script = match build {
        Some(Value::Boolean(false)) => None,
        Some(Value::String(path)) => Some(member_dir.join(path)),
        _ => Some(member_dir.join("build.rs")),
    };
    if let Some(script) = script.filter(|script| vfs.is_file(script)) {
        let reason = format!("{} is a build script", script.display());
        readers.own = Some(reason);
    }
    let DependencyNames {
        packages: dependencies,
        roots,
        lib_unknown,
    } = dependency_names(manifest, workspace_dependencies, members);
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    member_files(vfs, member_dir, member_dirs, &mut files, &mut skipped);
    let scanned: BTreeSet<PathBuf> = files.iter().map(|file| normalize_path(file)).collect();
    let mut unproven = skipped
        .first()
        .map(|dir| {
            format!(
                "{} is a folder that is skipped or cannot be read",
                dir.display()
            )
        })
        .or_else(|| unread_target(vfs, manifest, member_dir, &scanned));
    let mut lexed = Vec::new();
    for file in files {
        let Ok(text) = vfs.read_to_string(&file) else {
            readers
                .own
                .get_or_insert(format!("{} cannot be read", file.display()));
            continue;
        };
        if file.extension().is_some_and(|extension| extension == "rs") {
            lexed.push((file, lex(&text)));
        } else if text.contains("CARGO_PKG_VERSION") {
            readers
                .own
                .get_or_insert(format!("{} mentions CARGO_PKG_VERSION", file.display()));
        }
    }
    let own = manifest
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(Value::as_str)
        .map(normalized)
        .unwrap_or_default();
    let names_path = lexed
        .iter()
        .any(|(_, lexed)| names_a_path(&lexed.tokens, members, &own));
    let defined: BTreeSet<String> = lexed
        .iter()
        .flat_map(|(_, lexed)| defined_macros(&lexed.tokens))
        .collect();
    let file_access: BTreeSet<String> = lexed
        .iter()
        .flat_map(|(_, lexed)| file_access_macros(&lexed.tokens))
        .collect();
    let uses: Vec<UseNames> = lexed
        .iter()
        .map(|(_, lexed)| use_names(&lexed.tokens))
        .collect();
    let bound: BTreeMap<String, String> =
        uses.iter().flat_map(|names| names.bound.clone()).collect();
    let locals: BTreeSet<String> = uses
        .iter()
        .flat_map(|names| names.scopes.names.keys().cloned())
        .collect();
    let workspace = WorkspaceNames {
        members,
        dependencies: &dependencies,
        roots: &roots,
        locals: &locals,
        bound: &bound,
        names_path,
        lib_unknown,
    };
    for ((file, lexed), names) in lexed.iter().zip(&uses) {
        let aliased = exports_file_type_alias(&lexed.tokens, &bound);
        if (names.exported || aliased) && readers.shared.is_none() {
            let reason = format!("{} re-exports an imported file name", file.display());
            readers.shared = Some(reason.clone());
            unproven.get_or_insert(reason);
        }
        if unproven.is_none() {
            unproven = unproven_reference(
                &lexed.tokens,
                file,
                member_dir,
                member_dirs,
                &scanned,
                names,
                &workspace,
            );
        }
        let found = source_readers(
            lexed,
            file,
            member_dir,
            member_dirs,
            &defined,
            &file_access,
            &dependencies,
        );
        if readers.own.is_none() {
            readers.own = found.own;
        }
        if readers.workspace.is_none() {
            readers.workspace = found.workspace;
        }
    }
    if let Some(reason) = unproven {
        readers.own.get_or_insert_with(|| reason.clone());
        readers.workspace.get_or_insert(reason);
    }
    readers
}
