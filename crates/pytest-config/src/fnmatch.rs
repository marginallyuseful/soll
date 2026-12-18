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
    let negated = pattern[at + 1] == '!';
    let items = &pattern[at + 1 + usize::from(negated)..end];
    let mut found = false;
    let mut k = 0;
    while k < items.len() {
        if k + 2 < items.len() && items[k + 1] == '-' {
            found |= items[k] <= c && c <= items[k + 2];
            k += 3;
        } else {
            found |= items[k] == c;
            k += 1;
        }
    }
    Some((found != negated, end + 1))
}

pub(crate) fn path_surely_matches(pattern: &str, path: &str) -> bool {
    if !pattern.contains('/') {
        return fnmatch(pattern, path.rsplit('/').next().unwrap_or(path));
    }
    !pattern.starts_with('/') && fnmatch(&format!("*/{pattern}"), &format!("/{path}"))
}

pub(crate) fn path_may_match(pattern: &str, path: &str) -> bool {
    if !pattern.contains('/') {
        return path_surely_matches(pattern, path);
    }
    let anchored = if pattern.starts_with('/') {
        pattern.to_string()
    } else {
        format!("*/{pattern}")
    };
    fnmatch(&anchored, &format!("/{path}"))
        || suffix_starts(&anchored).any(|start| fnmatch(&anchored[start..], path))
}

fn suffix_starts(pattern: &str) -> impl Iterator<Item = usize> + '_ {
    pattern.char_indices().filter_map(|(index, c)| match c {
        '*' => Some(index),
        '/' => Some(index + 1),
        _ => None,
    })
}
