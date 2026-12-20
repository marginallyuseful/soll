use crate::fnmatch::{fnmatch, fnmatch_ignoring_case};

#[derive(Clone, Copy)]
pub(crate) enum Case {
    ExactOnly,
    ExactOrFolded,
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn segment_matches(pattern: &str, name: &str, case: Case) -> bool {
    if !pattern.contains(['*', '?', '[']) {
        return match case {
            Case::ExactOnly => pattern == name,
            Case::ExactOrFolded => pattern.eq_ignore_ascii_case(name),
        };
    }
    (pattern.starts_with('.') || !is_hidden(name))
        && match case {
            Case::ExactOnly => fnmatch(pattern, name),
            Case::ExactOrFolded => fnmatch_ignoring_case(pattern, name),
        }
}

fn segments_match(pattern: &[&str], path: &[&str], case: Case) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skipped| {
            path[..skipped].iter().all(|name| !is_hidden(name))
                && segments_match(rest, &path[skipped..], case)
        }),
        Some((segment, rest)) => path.split_first().is_some_and(|(name, tail)| {
            segment_matches(segment, name, case) && segments_match(rest, tail, case)
        }),
    }
}

fn segments_of(text: &str) -> Vec<&str> {
    text.split('/').filter(|part| !part.is_empty()).collect()
}

pub(crate) fn matches(pattern: &str, path: &str, case: Case) -> bool {
    let pattern = segments_of(pattern);
    if pattern.contains(&"**") {
        return segments_match(&pattern, &segments_of(path), case);
    }
    let mut names = path.split('/').filter(|part| !part.is_empty());
    pattern.iter().all(|segment| {
        names
            .next()
            .is_some_and(|name| segment_matches(segment, name, case))
    }) && names.next().is_none()
}

pub(crate) fn escape(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '*' | '?' | '[' => format!("[{c}]"),
            other => other.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_without_double_star_compare_each_segment() {
        assert!(matches("tests", "tests", Case::ExactOnly));
        assert!(matches("a/*/c", "a/b/c", Case::ExactOnly));
        assert!(matches("A/b", "a/B", Case::ExactOrFolded));
        assert!(!matches("A/b", "a/B", Case::ExactOnly));
        assert!(!matches("a/b", "a/b/c", Case::ExactOnly));
        assert!(!matches("a/b/c", "a/b", Case::ExactOnly));
        assert!(!matches("a/*", "a/.hidden", Case::ExactOnly));
        assert!(matches("a/**/c", "a/x/y/c", Case::ExactOnly));
    }
}
