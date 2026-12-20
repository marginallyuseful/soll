trait Unit: Copy {
    fn char(self) -> char;
}

impl Unit for u8 {
    fn char(self) -> char {
        char::from(self)
    }
}

impl Unit for char {
    fn char(self) -> char {
        self
    }
}

pub(crate) fn fnmatch(pattern: &str, name: &str) -> bool {
    if pattern.is_ascii() && name.is_ascii() {
        return matches(pattern.as_bytes(), name.as_bytes());
    }
    fnmatch_chars(pattern, name)
}

fn fnmatch_chars(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    matches(&pattern, &name)
}

fn matches<U: Unit>(pattern: &[U], name: &[U]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && pattern[p].char() == '*' {
            star = Some((p, n));
            p += 1;
            continue;
        }
        if let Some(next) = p
            .lt(&pattern.len())
            .then(|| single(pattern, p, name[n].char()))
            .flatten()
        {
            p = next;
            n += 1;
            continue;
        }
        match star {
            Some((star_p, star_n)) => {
                p = star_p + 1;
                n = star_n + 1;
                star = Some((star_p, star_n + 1));
            }
            None => return false,
        }
    }
    pattern[p..].iter().all(|c| c.char() == '*')
}

fn single<U: Unit>(pattern: &[U], at: usize, c: char) -> Option<usize> {
    match pattern[at].char() {
        '?' => Some(at + 1),
        '[' => match bracket(pattern, at, c) {
            Some((true, next)) => Some(next),
            Some((false, _)) => None,
            None => (c == '[').then_some(at + 1),
        },
        literal => (literal == c).then_some(at + 1),
    }
}

fn bracket<U: Unit>(pattern: &[U], at: usize, c: char) -> Option<(bool, usize)> {
    let unit_at = |index: usize| pattern.get(index).map(|unit| unit.char());
    let mut end = at + 1;
    if unit_at(end) == Some('!') {
        end += 1;
    }
    if unit_at(end) == Some(']') {
        end += 1;
    }
    while end < pattern.len() && pattern[end].char() != ']' {
        end += 1;
    }
    if end >= pattern.len() {
        return None;
    }
    let stuff: Vec<char> = pattern[at + 1..end]
        .iter()
        .map(|unit| unit.char())
        .collect();
    Some((bracket_contains(&stuff, c), end + 1))
}

fn bracket_chunks(stuff: &[char]) -> Vec<Vec<char>> {
    let mut chunks: Vec<Vec<char>> = Vec::new();
    let mut start = 0;
    let mut search = if stuff.first() == Some(&'!') { 2 } else { 1 };
    while let Some(offset) = stuff
        .get(search..)
        .and_then(|rest| rest.iter().position(|c| *c == '-'))
    {
        let dash = search + offset;
        chunks.push(stuff[start..dash].to_vec());
        start = dash + 1;
        search = dash + 3;
    }
    let last = stuff[start..].to_vec();
    match (last.is_empty(), chunks.last_mut()) {
        (true, Some(previous)) => previous.push('-'),
        _ => chunks.push(last),
    }
    for index in (1..chunks.len()).rev() {
        let reversed = matches!(
            (chunks[index - 1].last(), chunks[index].first()),
            (Some(low), Some(high)) if low > high
        );
        if reversed {
            let next = chunks.remove(index);
            let previous = &mut chunks[index - 1];
            previous.pop();
            previous.extend(next.into_iter().skip(1));
        }
    }
    chunks
}

fn bracket_contains(stuff: &[char], c: char) -> bool {
    let chunks = bracket_chunks(stuff);
    let negated = chunks[0].first() == Some(&'!');
    let mut singles: Vec<char> = Vec::new();
    let mut ranges: Vec<(char, char)> = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let first = if index == 0 { usize::from(negated) } else { 1 };
        let last = if index + 1 < chunks.len() {
            chunk.len().saturating_sub(1)
        } else {
            chunk.len()
        };
        singles.extend(chunk.get(first..last).unwrap_or_default());
        if let (Some(&low), Some(&high)) = (
            index
                .checked_sub(1)
                .and_then(|before| chunks[before].last()),
            chunk.first(),
        ) {
            ranges.push((low, high));
        }
    }
    let found = singles.contains(&c) || ranges.iter().any(|(low, high)| *low <= c && c <= *high);
    found != negated
}

pub(crate) fn path_surely_matches(pattern: &str, path: &str) -> bool {
    if !pattern.contains('/') {
        return fnmatch(pattern, path.rsplit('/').next().unwrap_or(path));
    }
    !pattern.starts_with('/') && fnmatch(&format!("*/{pattern}"), &format!("/{path}"))
}

pub(crate) fn fnmatch_ignoring_case(pattern: &str, name: &str) -> bool {
    fnmatch(pattern, name)
        || (has_ascii_uppercase(pattern) || has_ascii_uppercase(name))
            && fnmatch(&pattern.to_ascii_lowercase(), &name.to_ascii_lowercase())
}

pub(crate) fn path_may_match(pattern: &str, path: &str) -> bool {
    path_may_match_with_case(pattern, path)
        || (has_ascii_uppercase(pattern) || has_ascii_uppercase(path))
            && path_may_match_with_case(&pattern.to_ascii_lowercase(), &path.to_ascii_lowercase())
}

fn has_ascii_uppercase(text: &str) -> bool {
    text.bytes().any(|byte| byte.is_ascii_uppercase())
}

fn path_may_match_with_case(pattern: &str, path: &str) -> bool {
    if !pattern.contains('/') {
        return path_surely_matches(pattern, path);
    }
    let anchored = if pattern.starts_with('/') {
        pattern.to_string()
    } else {
        format!("*/{pattern}")
    };
    fnmatch(&anchored, &format!("/{path}"))
        || candidate_suffixes(&anchored.chars().collect::<Vec<_>>())
            .iter()
            .any(|suffix| fnmatch(suffix, path))
}

fn candidate_suffixes(pattern: &[char]) -> Vec<String> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < pattern.len() {
        match pattern[at] {
            '*' => starts.push(at),
            '/' | '?' => starts.push(at + 1),
            '[' => {
                if let Some((matches_slash, next)) = bracket(pattern, at, '/') {
                    starts.extend(matches_slash.then_some(next));
                    at = next - 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    starts
        .into_iter()
        .map(|start| pattern[start..].iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERNS: [&str; 14] = [
        "test_*.py",
        "*_test.py",
        "test?.py",
        "[abc]*",
        "[!abc]*",
        "[a-c]x",
        "[]]x",
        "[!]]x",
        "[a-]x",
        "[z-a]x",
        "[",
        "*.egg",
        ".*",
        "{arch}",
    ];
    const NAMES: [&str; 12] = [
        "test_one.py",
        "one_test.py",
        "test1.py",
        "apple",
        "zebra",
        "bx",
        "]x",
        "-x",
        "[",
        "pkg.egg",
        ".git",
        "{arch}",
    ];

    #[test]
    fn ascii_matching_equals_char_matching() {
        for pattern in PATTERNS {
            for name in NAMES {
                assert_eq!(
                    fnmatch(pattern, name),
                    fnmatch_chars(pattern, name),
                    "{pattern} against {name}"
                );
            }
        }
    }

    #[test]
    fn fnmatch_ignoring_case_folds_both_sides() {
        assert!(fnmatch_ignoring_case("Tests", "tests"));
        assert!(fnmatch_ignoring_case("tests", "TESTS"));
        assert!(!fnmatch_ignoring_case("tests", "test"));
    }

    #[test]
    fn path_may_match_folds_case_only_when_needed() {
        assert!(path_may_match("Test_*.py", "a/test_x.py"));
        assert!(path_may_match("test_*.py", "a/TEST_X.py"));
        assert!(!path_may_match("test_*.py", "a/x.py"));
    }
}
