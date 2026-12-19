pub(crate) fn fnmatch(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
            continue;
        }
        if let Some(next) = p
            .lt(&pattern.len())
            .then(|| single(&pattern, p, name[n]))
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
    pattern[p..].iter().all(|c| *c == '*')
}

fn single(pattern: &[char], at: usize, c: char) -> Option<usize> {
    match pattern[at] {
        '?' => Some(at + 1),
        '[' => match bracket(pattern, at, c) {
            Some((true, next)) => Some(next),
            Some((false, _)) => None,
            None => (c == '[').then_some(at + 1),
        },
        literal => (literal == c).then_some(at + 1),
    }
}

fn bracket(pattern: &[char], at: usize, c: char) -> Option<(bool, usize)> {
    let mut end = at + 1;
    if pattern.get(end) == Some(&'!') {
        end += 1;
    }
    if pattern.get(end) == Some(&']') {
        end += 1;
    }
    while end < pattern.len() && pattern[end] != ']' {
        end += 1;
    }
    if end >= pattern.len() {
        return None;
    }
    Some((bracket_contains(&pattern[at + 1..end], c), end + 1))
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
    fnmatch(pattern, name) || fnmatch(&pattern.to_ascii_lowercase(), &name.to_ascii_lowercase())
}

pub(crate) fn path_may_match(pattern: &str, path: &str) -> bool {
    path_may_match_with_case(pattern, path)
        || path_may_match_with_case(&pattern.to_ascii_lowercase(), &path.to_ascii_lowercase())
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
