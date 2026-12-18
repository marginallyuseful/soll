use crate::fnmatch::fnmatch_ignoring_case;

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn segment_matches(pattern: &str, name: &str) -> bool {
    if !pattern.contains(['*', '?', '[']) {
        return pattern.eq_ignore_ascii_case(name);
    }
    (pattern.starts_with('.') || !is_hidden(name)) && fnmatch_ignoring_case(pattern, name)
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skipped| {
            path[..skipped].iter().all(|name| !is_hidden(name))
                && segments_match(rest, &path[skipped..])
        }),
        Some((segment, rest)) => path.split_first().is_some_and(|(name, tail)| {
            segment_matches(segment, name) && segments_match(rest, tail)
        }),
    }
}

pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    let split = |text: &str| -> Vec<String> {
        text.split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    };
    let pattern = split(pattern);
    let path = split(path);
    let pattern: Vec<&str> = pattern.iter().map(String::as_str).collect();
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    segments_match(&pattern, &path)
}

pub(crate) fn escape(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '*' | '?' | '[' => format!("[{c}]"),
            other => other.to_string(),
        })
        .collect()
}
