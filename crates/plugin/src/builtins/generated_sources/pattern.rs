use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Placeholder(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPattern {
    text: String,
    segments: Vec<Segment>,
}

pub type Captures = Vec<(String, String)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    Empty,
    Absolute,
    ParentTraversal,
    UnclosedPlaceholder,
    UnopenedPlaceholder,
    InvalidPlaceholderName(String),
    AdjacentPlaceholders,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatternError::Empty => write!(f, "the pattern is empty"),
            PatternError::Absolute => write!(f, "the pattern must be relative to the root"),
            PatternError::ParentTraversal => write!(f, "the pattern must not contain '..'"),
            PatternError::UnclosedPlaceholder => write!(f, "a '{{' has no matching '}}'"),
            PatternError::UnopenedPlaceholder => write!(f, "a '}}' has no matching '{{'"),
            PatternError::InvalidPlaceholderName(name) => {
                write!(f, "'{{{name}}}' is not a valid placeholder name")
            }
            PatternError::AdjacentPlaceholders => {
                write!(f, "two placeholders need literal text between them")
            }
        }
    }
}

fn is_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

impl PathPattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let text = text.strip_prefix("./").unwrap_or(text);
        if text.is_empty() {
            return Err(PatternError::Empty);
        }
        if text.starts_with('/') {
            return Err(PatternError::Absolute);
        }
        if text.split('/').any(|component| component == "..") {
            return Err(PatternError::ParentTraversal);
        }

        let mut segments: Vec<Segment> = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let open = rest.find('{');
            let literal = &rest[..open.unwrap_or(rest.len())];
            if literal.contains('}') {
                return Err(PatternError::UnopenedPlaceholder);
            }
            if !literal.is_empty() {
                segments.push(Segment::Literal(literal.to_string()));
            }
            let Some(open) = open else {
                break;
            };
            let after_open = &rest[open + 1..];
            let close = after_open
                .find('}')
                .ok_or(PatternError::UnclosedPlaceholder)?;
            let name = &after_open[..close];
            if !is_placeholder_name(name) {
                return Err(PatternError::InvalidPlaceholderName(name.to_string()));
            }
            if matches!(segments.last(), Some(Segment::Placeholder(_))) {
                return Err(PatternError::AdjacentPlaceholders);
            }
            segments.push(Segment::Placeholder(name.to_string()));
            rest = &after_open[close + 1..];
        }

        Ok(Self {
            text: text.to_string(),
            segments,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn placeholders(&self) -> impl Iterator<Item = &str> {
        self.segments.iter().filter_map(|segment| match segment {
            Segment::Placeholder(name) => Some(name.as_str()),
            Segment::Literal(_) => None,
        })
    }

    pub fn literal_prefix(&self) -> &str {
        match self.segments.first() {
            Some(Segment::Literal(literal)) => literal,
            _ => "",
        }
    }

    pub fn captures(&self, path: &str) -> Option<Captures> {
        let mut captures = Captures::new();
        match_segments(&self.segments, path, &mut captures).then_some(captures)
    }

    pub fn substitute(&self, captures: &Captures) -> Option<String> {
        let mut path = String::with_capacity(self.text.len());
        for segment in &self.segments {
            match segment {
                Segment::Literal(literal) => path.push_str(literal),
                Segment::Placeholder(name) => {
                    let (_, value) = captures.iter().find(|(captured, _)| captured == name)?;
                    path.push_str(value);
                }
            }
        }
        Some(path)
    }
}

fn first_char_len(text: &str) -> usize {
    text.chars().next().map_or(1, char::len_utf8)
}

fn match_segments(segments: &[Segment], path: &str, captures: &mut Captures) -> bool {
    let Some((first, rest)) = segments.split_first() else {
        return path.is_empty();
    };
    match first {
        Segment::Literal(literal) => path
            .strip_prefix(literal.as_str())
            .is_some_and(|remaining| match_segments(rest, remaining, captures)),
        Segment::Placeholder(name) => {
            let Some(Segment::Literal(next)) = rest.first() else {
                if path.is_empty() {
                    return false;
                }
                captures.push((name.clone(), path.to_string()));
                return true;
            };
            let mut search_from = first_char_len(path);
            while let Some(found) = path
                .get(search_from..)
                .and_then(|tail| tail.find(next.as_str()))
            {
                let end = search_from + found;
                let depth = captures.len();
                captures.push((name.clone(), path[..end].to_string()));
                if match_segments(rest, &path[end..], captures) {
                    return true;
                }
                captures.truncate(depth);
                search_from = end + first_char_len(&path[end..]);
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(text: &str) -> PathPattern {
        PathPattern::parse(text).expect("a valid pattern")
    }

    fn captured(pairs: &[(&str, &str)]) -> Captures {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn generated_sources_pattern_captures_a_path_with_several_directories() {
        let output = pattern("packages/proto/src/generated/{path}_pb.ts");

        assert_eq!(
            output.captures("packages/proto/src/generated/acme/file/v1/file_pb.ts"),
            Some(captured(&[("path", "acme/file/v1/file")]))
        );
    }

    #[test]
    fn generated_sources_pattern_rejects_a_path_with_another_prefix_or_suffix() {
        let output = pattern("packages/proto/src/generated/{path}_pb.ts");

        assert_eq!(
            output.captures("packages/other/src/generated/a_pb.ts"),
            None
        );
        assert_eq!(
            output.captures("packages/proto/src/generated/acme/file_pb.js"),
            None
        );
        assert_eq!(
            output.captures("packages/proto/src/generated/acme/file.ts"),
            None
        );
    }

    #[test]
    fn generated_sources_pattern_does_not_capture_an_empty_value() {
        let output = pattern("generated/{path}_pb.ts");

        assert_eq!(output.captures("generated/_pb.ts"), None);
    }

    #[test]
    fn generated_sources_pattern_without_a_placeholder_matches_only_the_exact_path() {
        let output = pattern("src/generated/schema.ts");

        assert_eq!(output.captures("src/generated/schema.ts"), Some(vec![]));
        assert_eq!(output.captures("src/generated/schema.tsx"), None);
    }

    #[test]
    fn generated_sources_pattern_captures_two_placeholders() {
        let output = pattern("packages/{package}/src/generated/{path}_pb.ts");

        assert_eq!(
            output.captures("packages/proto/src/generated/acme/v1/file_pb.ts"),
            Some(captured(&[("package", "proto"), ("path", "acme/v1/file")]))
        );
    }

    #[test]
    fn generated_sources_pattern_backtracks_when_the_literal_occurs_in_the_captured_value() {
        let output = pattern("generated/{path}_pb.ts");

        assert_eq!(
            output.captures("generated/acme/file_pb_v2_pb.ts"),
            Some(captured(&[("path", "acme/file_pb_v2")]))
        );
    }

    #[test]
    fn generated_sources_pattern_substitutes_the_captured_values() {
        let source = pattern("proto/{path}.proto");

        assert_eq!(
            source.substitute(&captured(&[("path", "acme/file/v1/file")])),
            Some("proto/acme/file/v1/file.proto".to_string())
        );
    }

    #[test]
    fn generated_sources_pattern_substitutes_a_placeholder_more_than_once() {
        let source = pattern("schemas/{name}/{name}.proto");

        assert_eq!(
            source.substitute(&captured(&[("name", "file")])),
            Some("schemas/file/file.proto".to_string())
        );
    }

    #[test]
    fn generated_sources_pattern_substitution_keeps_a_literal_source() {
        let source = pattern("packages/proto/scripts/generate.mjs");

        assert_eq!(
            source.substitute(&captured(&[("path", "acme/file")])),
            Some("packages/proto/scripts/generate.mjs".to_string())
        );
    }

    #[test]
    fn generated_sources_pattern_substitution_fails_for_an_unknown_placeholder() {
        let source = pattern("proto/{other}.proto");

        assert_eq!(source.substitute(&captured(&[("path", "acme/file")])), None);
    }

    #[test]
    fn generated_sources_pattern_reports_the_literal_prefix() {
        assert_eq!(
            pattern("packages/proto/src/generated/{path}_pb.ts").literal_prefix(),
            "packages/proto/src/generated/"
        );
        assert_eq!(pattern("{path}_pb.ts").literal_prefix(), "");
    }

    #[test]
    fn generated_sources_pattern_removes_a_leading_dot_slash() {
        assert_eq!(
            pattern("./proto/{path}.proto").as_str(),
            "proto/{path}.proto"
        );
    }

    #[test]
    fn generated_sources_pattern_rejects_malformed_text() {
        let malformed = [
            ("", PatternError::Empty),
            ("/abs/{path}.ts", PatternError::Absolute),
            ("../outside/{path}.ts", PatternError::ParentTraversal),
            ("generated/{path_pb.ts", PatternError::UnclosedPlaceholder),
            ("generated/path}_pb.ts", PatternError::UnopenedPlaceholder),
            (
                "generated/{}_pb.ts",
                PatternError::InvalidPlaceholderName(String::new()),
            ),
            (
                "generated/{a/b}_pb.ts",
                PatternError::InvalidPlaceholderName("a/b".to_string()),
            ),
            (
                "generated/{dir}{name}.ts",
                PatternError::AdjacentPlaceholders,
            ),
        ];

        for (text, error) in malformed {
            assert_eq!(PathPattern::parse(text), Err(error), "{text}");
        }
    }
}
