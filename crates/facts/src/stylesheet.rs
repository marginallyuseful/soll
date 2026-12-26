//! Scanner for the files that a Sass or Less stylesheet loads.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::{AnnotationKey, FileCategory, FileId, RootRelativePath, TypeTag, Vfs};

use crate::types::{ContentHash, FileFact};

/// Annotation key of the load specifiers of a `.scss` or `.less` file, in source order.
pub const STYLESHEET_LOADS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("stylesheet.loads", TypeTag::VecString);

/// The dialect of a stylesheet that has load rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// Sass syntax with braces (`.scss`).
    Scss,
    /// Less syntax (`.less`).
    Less,
}

impl Dialect {
    /// Returns the dialect of a root-relative path, or `None` for any other file.
    pub fn of_path(path: &str) -> Option<Self> {
        match path.rsplit_once('.')?.1 {
            "scss" => Some(Self::Scss),
            "less" => Some(Self::Less),
            _ => None,
        }
    }
}

/// Marks a Sass `@import` specifier in [`STYLESHEET_LOADS`]. The compiler also reads an import-only file for it.
pub const IMPORT_MARK: &str = "import:";

/// Returns the specifiers of the files that a Sass or Less file loads, in source order.
///
/// Rules that load a file:
/// - `@use`, `@forward` and `@include meta.load-css(...)` with a quoted literal (SCSS).
///   The `meta` namespace can have any name, and `load_css` is the same mixin.
///   The literal can have the label `$url:`. A computed argument gives no specifier.
/// - `@import` of one or more quoted strings (SCSS, with [`IMPORT_MARK`] before each),
///   or of one quoted string or `url(...)` (Less, with the options `reference`, `less`, `css`, `inline`).
///
/// The scanner skips block comments and line comments between the tokens of a rule and
/// outside of rules. It skips the body of an unquoted `url(...)`, so a `//` in it starts no comment.
/// A plain CSS import loads no file: a `url(...)`, a string followed by a media query or
/// `supports(...)`, a name that ends with `.css`, a URL and an interpolated name.
pub fn stylesheet_loads(source: &str, dialect: Dialect) -> Vec<String> {
    Scanner::new(source, dialect).scan()
}

struct Scanner<'s> {
    source: &'s str,
    bytes: &'s [u8],
    dialect: Dialect,
    #[cfg(test)]
    reads: std::cell::Cell<usize>,
}

impl<'s> Scanner<'s> {
    fn new(source: &'s str, dialect: Dialect) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            dialect,
            #[cfg(test)]
            reads: std::cell::Cell::new(0),
        }
    }

    fn at(&self, index: usize) -> Option<u8> {
        #[cfg(test)]
        self.reads.set(self.reads.get() + 1);
        self.bytes.get(index).copied()
    }

    fn scan(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut index = 0;
        while let Some(byte) = self.at(index) {
            index = match byte {
                b'/' if self.at(index + 1) == Some(b'*') => self.block_comment_end(index),
                b'/' if self.at(index + 1) == Some(b'/') => self.line_end(index),
                b'"' | b'\'' => self.string_end(index).0,
                b'@' => self.rule(index, &mut found),
                b'u' | b'U' if self.is_url_start(index) => self.url(index).1,
                _ => index + 1,
            };
        }
        found
    }

    fn rule(&self, at: usize, found: &mut Vec<String>) -> usize {
        let start = at + 1;
        let mut end = start;
        while self
            .at(end)
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'-')
        {
            end += 1;
        }
        match (&self.source[start..end], self.dialect) {
            ("use" | "forward", Dialect::Scss) => self.first_string(end, found),
            ("include", Dialect::Scss) => self.include(end, found),
            ("import", Dialect::Scss) => self.scss_import(end, found),
            ("import", Dialect::Less) => self.less_import(end, found),
            _ => end,
        }
    }

    fn first_string(&self, from: usize, found: &mut Vec<String>) -> usize {
        let at = self.trivia(from);
        if !matches!(self.at(at), Some(b'"' | b'\'')) {
            return at;
        }
        let Some((text, end)) = self.quoted(at) else {
            return at + 1;
        };
        if loads_a_file(&text, true) {
            found.push(text);
        }
        end
    }

    fn include(&self, from: usize, found: &mut Vec<String>) -> usize {
        let mut at = self.trivia(from);
        let (name, end) = self.identifier(at);
        at = end;
        if !is_load_css(name) {
            if self.at(at) != Some(b'.') {
                return at;
            }
            let (member, end) = self.identifier(at + 1);
            if !is_load_css(member) {
                return end;
            }
            at = end;
        }
        at = self.trivia(at);
        if self.at(at) != Some(b'(') {
            return at;
        }
        at = self.trivia(at + 1);
        if self.at(at) == Some(b'$') {
            let (label, end) = self.identifier(at + 1);
            if label != "url" {
                return end;
            }
            at = self.trivia(end);
            if self.at(at) != Some(b':') {
                return at;
            }
            at = self.trivia(at + 1);
        }
        if !matches!(self.at(at), Some(b'"' | b'\'')) {
            return at;
        }
        let Some((text, end)) = self.quoted(at) else {
            return at + 1;
        };
        let after = self.trivia(end);
        if matches!(self.at(after), Some(b',' | b')')) && loads_a_file(&text, true) {
            found.push(text);
        }
        end
    }

    fn scss_import(&self, from: usize, found: &mut Vec<String>) -> usize {
        let mut at = from;
        loop {
            at = self.trivia(at);
            let after = match self.at(at) {
                Some(b'"' | b'\'') => {
                    let Some((text, end)) = self.quoted(at) else {
                        return at + 1;
                    };
                    let after = self.trivia(end);
                    let ends_rule = matches!(self.at(after), None | Some(b',' | b';' | b'}'));
                    if ends_rule && loads_a_file(&text, false) {
                        found.push(format!("{IMPORT_MARK}{text}"));
                    }
                    after
                }
                Some(b'u' | b'U') if self.is_url_start(at) => self.trivia(self.url(at).1),
                _ => return at,
            };
            if self.at(after) != Some(b',') {
                return after;
            }
            at = after + 1;
        }
    }

    fn less_import(&self, from: usize, found: &mut Vec<String>) -> usize {
        let mut at = self.trivia(from);
        let mut options = "";
        if self.at(at) == Some(b'(') {
            let mut close = at + 1;
            while self.at(close).is_some_and(|byte| byte != b')') {
                close += 1;
            }
            options = &self.source[at + 1..close.min(self.bytes.len())];
            at = self.trivia(close + 1);
        }
        let (text, end) = match self.at(at) {
            Some(b'"' | b'\'') => match self.quoted(at) {
                Some((text, end)) => (Some(text), end),
                None => return at + 1,
            },
            Some(b'u' | b'U') if self.is_url_start(at) => self.url(at),
            _ => return at,
        };
        let has = |name: &str| options.split(',').any(|option| option.trim() == name);
        if let Some(text) = text {
            if !has("css") && loads_a_file(&text, has("less") || has("inline")) {
                found.push(text);
            }
        }
        end
    }

    fn identifier(&self, from: usize) -> (&'s str, usize) {
        let mut end = from;
        while self.at(end).is_some_and(is_identifier_byte) {
            end += 1;
        }
        (&self.source[from..end], end)
    }

    fn trivia(&self, from: usize) -> usize {
        let mut index = from;
        loop {
            match self.at(index) {
                Some(byte) if byte.is_ascii_whitespace() => index += 1,
                Some(b'/') if self.at(index + 1) == Some(b'*') => {
                    index = self.block_comment_end(index);
                }
                Some(b'/') if self.at(index + 1) == Some(b'/') => index = self.line_end(index),
                _ => return index,
            }
        }
    }

    fn block_comment_end(&self, open: usize) -> usize {
        let mut index = open + 2;
        while self.at(index).is_some() {
            if self.at(index) == Some(b'*') && self.at(index + 1) == Some(b'/') {
                return index + 2;
            }
            index += 1;
        }
        self.bytes.len()
    }

    fn line_end(&self, from: usize) -> usize {
        let mut index = from;
        while self.at(index).is_some_and(|byte| byte != b'\n') {
            index += 1;
        }
        index
    }

    fn string_end(&self, open: usize) -> (usize, bool) {
        let quote = self.bytes[open];
        let mut index = open + 1;
        while let Some(byte) = self.at(index) {
            match byte {
                b'\\' => index += 2,
                byte if byte == quote => return (index + 1, true),
                b'\n' => return (index + 1, false),
                _ => index += 1,
            }
        }
        (self.bytes.len(), false)
    }

    fn quoted(&self, open: usize) -> Option<(String, usize)> {
        let (end, closed) = self.string_end(open);
        closed.then(|| (self.source[open + 1..end - 1].to_owned(), end))
    }

    fn is_url_start(&self, index: usize) -> bool {
        let named = (0..4).all(|offset| {
            self.at(index + offset)
                .is_some_and(|byte| byte.eq_ignore_ascii_case(&b"url("[offset]))
        });
        named && (index == 0 || !is_identifier_byte(self.bytes[index - 1]))
    }

    fn url(&self, start: usize) -> (Option<String>, usize) {
        let mut at = start + 4;
        while self.at(at).is_some_and(|byte| byte.is_ascii_whitespace()) {
            at += 1;
        }
        if matches!(self.at(at), Some(b'"' | b'\'')) {
            let Some((text, end)) = self.quoted(at) else {
                return (None, at + 1);
            };
            let mut close = end;
            while self
                .at(close)
                .is_some_and(|byte| byte.is_ascii_whitespace())
            {
                close += 1;
            }
            let after = if self.at(close) == Some(b')') {
                close + 1
            } else {
                end
            };
            return (Some(text), after);
        }
        let mut index = at;
        let mut depth = 0usize;
        while let Some(byte) = self.at(index) {
            match byte {
                b'\\' => index += 2,
                b'#' if self.at(index + 1) == Some(b'{') => {
                    depth += 1;
                    index += 2;
                }
                b'}' if depth > 0 => {
                    depth -= 1;
                    index += 1;
                }
                b')' if depth == 0 => {
                    let text = self.source[at..index].trim();
                    return ((!text.is_empty()).then(|| text.to_owned()), index + 1);
                }
                _ => index += 1,
            }
        }
        (None, self.bytes.len())
    }
}

fn is_load_css(name: &str) -> bool {
    name.len() == "load-css".len() && name.replace('_', "-") == "load-css"
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

pub(crate) fn extract_stylesheet_file(
    path: &Path,
    rel_path: RootRelativePath,
    category: FileCategory,
    file_id: FileId,
    vfs: &dyn Vfs,
) -> Option<FileFact> {
    let dialect = Dialect::of_path(rel_path.as_str())?;
    let content = vfs.read_to_string(path).ok()?;
    let loads = stylesheet_loads(&content, dialect);
    if loads.is_empty() {
        return None;
    }
    let mut annotations = Annotations::new();
    annotations.set(&STYLESHEET_LOADS, &loads);
    Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash: ContentHash::from_bytes(content.as_bytes()),
        parsed: soll_parser::types::ParsedFile {
            file_id,
            imports: Vec::new(),
            exports: Vec::new(),
            annotations: Annotations::new(),
        },
        annotations,
    })
}

fn loads_a_file(specifier: &str, reads_css: bool) -> bool {
    let has_scheme = specifier
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains('/'));
    let plain_css = (specifier.ends_with(".css") && !reads_css) || specifier.starts_with("//");
    let interpolated = specifier.contains("#{") || specifier.contains("@{");
    !(specifier.is_empty() || has_scheme || plain_css || interpolated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scss_rules_give_the_specifiers_of_loaded_files() {
        let source = "@use \"theme\";\n\
            @use 'sass:math';\n\
            @use \"./colors\" as c with ($a: 1);\n\
            @forward \"tokens\" show $x;\n\
            @import \"one\", './two';\n\
            @import 'plain.css';\n\
            @import url(plain);\n\
            @import \"https://example.invalid/a.scss\";\n\
            @import \"dir/#{$name}\";\n\
            // @use \"line-comment\";\n\
            /* @use \"block-comment\"; */\n\
            .a::before { content: \"@use 'in-string'\"; }\n\
            @use \"last\"\n";
        assert_eq!(
            stylesheet_loads(source, Dialect::Scss),
            [
                "theme",
                "./colors",
                "tokens",
                "import:one",
                "import:./two",
                "last"
            ]
        );
    }

    #[test]
    fn less_rules_give_the_specifiers_of_loaded_files() {
        let source = "@import \"vars\";\n\
            @import (reference) \"./mixins.less\";\n\
            @import (css, optional) url(\"plain.css\");\n\
            @import (less) \"theme.css\";\n\
            @import url(\"urlform.less\");\n\
            @import \"@{themes}/dark\";\n\
            @use \"not-less\";\n";
        assert_eq!(
            stylesheet_loads(source, Dialect::Less),
            ["vars", "./mixins.less", "theme.css", "urlform.less"]
        );
    }

    fn loads(source: &str, dialect: Dialect) -> Vec<String> {
        stylesheet_loads(source, dialect)
    }

    #[test]
    fn a_comment_between_the_tokens_of_a_rule_keeps_the_specifier() {
        let scss = "@import 'a', // c\n'b', /* c */ 'c';\n\
            @use /* c */ 'd';\n@forward // c\n 'e' /* c */ show $x;\n@use 'f' as /* c */ g;\n";
        assert_eq!(
            loads(scss, Dialect::Scss),
            ["import:a", "import:b", "import:c", "d", "e", "f"]
        );
        let less = "@import // c\n'a';\n@import (reference) /* c */ 'b';\n";
        assert_eq!(loads(less, Dialect::Less), ["a", "b"]);
    }

    #[test]
    fn a_literal_load_css_gives_a_specifier_under_any_namespace() {
        let source = "@use 'sass:meta';\n@use 'sass:meta' as m;\n\
            .a { @include meta.load-css('one'); @include m.load-css(\"two\", $with: (a: 1)); }\n\
            .b { @include load-css('three'); @include meta.load-css($name); }\n\
            .c { @include meta.load-css('four' + $x); @include meta.load-css('#{$y}'); }\n";
        assert_eq!(loads(source, Dialect::Scss), ["one", "two", "three"]);
    }

    #[test]
    fn a_load_css_with_a_url_label_or_an_underscore_gives_a_specifier() {
        let source = "@include meta.load-css($url: 'one');\n\
            @include meta.load_css('two');\n\
            @include meta.load_css( $url /* c */ : /* c */ \"three\", $with: (a: 1));\n\
            @include load_css($url: 'four');\n\
            @include meta.load-css($with: (a: 1), $url: 'five');\n\
            @include meta.load-css($other: 'six');\n\
            @include meta.load-css($url: $name);\n\
            @include meta.load-css($url 'seven');\n";
        assert_eq!(
            loads(source, Dialect::Scss),
            ["one", "two", "three", "four"]
        );
    }

    #[test]
    fn an_unquoted_url_with_slashes_hides_nothing() {
        let forms = [
            ".a{b:url(http://x.invalid/y.png)} @import 'm';",
            ".a{b:url(data:image/png;base64,AA//BB)} @import 'm';",
            ".a{b:url(a\\)b//c)} @import 'm';",
            ".a{b:url(#{$x}//y)} @import 'm';",
            ".a{b:URL( http://x.invalid/y.png )}\n@import 'm';",
        ];
        for form in forms {
            assert_eq!(loads(form, Dialect::Scss), ["import:m"], "{form}");
            assert_eq!(loads(form, Dialect::Less), ["m"], "{form}");
        }
        for form in [
            "@import url(foo), 'm';",
            "@import url(#{$x}), 'm';",
            "@import url(data:a//b), 'm';",
        ] {
            assert_eq!(loads(form, Dialect::Scss), ["import:m"], "{form}");
        }
    }

    #[test]
    fn a_plain_css_import_of_sass_gives_no_specifier() {
        let forms = [
            "@import url('theme');",
            "@import url(theme);",
            "@import 'theme' screen;",
            "@import 'theme' screen and (min-width: 1px);",
            "@import 'theme' supports(display: grid);",
            "@import 'theme.css';",
            "@import 'http://x.invalid/theme';",
            "@import '//x.invalid/theme';",
        ];
        for form in forms {
            assert_eq!(loads(form, Dialect::Scss), Vec::<String>::new(), "{form}");
        }
    }

    #[test]
    fn a_less_import_names_the_file_that_the_compiler_reads() {
        let source =
            "@import url(a.less);\n@import (inline) 'b.css';\n@import (less) url(c.css);\n\
            @import (css) 'd.less';\n@import (reference) 'e.css';\n@import url(f.css);\n\
            @import 'g' screen;\n@import (optional, reference) 'h';\n";
        assert_eq!(
            loads(source, Dialect::Less),
            ["a.less", "b.css", "c.css", "g", "h"]
        );
    }

    fn reads_of(source: &str, dialect: Dialect) -> usize {
        let scanner = Scanner::new(source, dialect);
        scanner.scan();
        scanner.reads.get()
    }

    #[test]
    fn the_scan_reads_each_byte_a_bounded_number_of_times() {
        for (unit, dialect) in [
            ("@import url(", Dialect::Scss),
            ("@import url(", Dialect::Less),
            ("@import (", Dialect::Less),
            ("@use /*", Dialect::Scss),
            ("@import 'a', url(", Dialect::Scss),
            ("a{b:url(", Dialect::Scss),
            ("@include meta.load-css(", Dialect::Scss),
        ] {
            let source = unit.repeat(20_000);
            let reads = reads_of(&source, dialect);
            assert!(
                reads <= 8 * source.len(),
                "{unit}: {reads} reads for {} bytes",
                source.len()
            );
        }
    }
}
