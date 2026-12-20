pub(crate) struct Section {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

impl Section {
    pub fn value_ignoring_case(&self, name: &str) -> Option<&str> {
        self.entry_ignoring_case(name).map(|(_, value)| value)
    }

    pub fn entry_ignoring_case(&self, name: &str) -> Option<(&str, &str)> {
        self.entries
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }
}

pub(crate) struct Ini {
    pub sections: Vec<Section>,
}

impl Ini {
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.name == name)
    }
}

enum Line {
    Blank,
    Section(String),
    Value(String, String),
    Continuation(String),
}

fn is_comment(line: &str) -> bool {
    matches!(line.trim_start().chars().next(), None | Some('#' | ';'))
}

fn classify(line: &str) -> Result<Line, String> {
    if is_comment(line) {
        return Ok(Line::Blank);
    }
    let line = line.trim_end();
    if line.is_empty() {
        return Ok(Line::Blank);
    }
    if line.starts_with('[') {
        let mut header = line;
        for comment in ['#', ';'] {
            header = header.split(comment).next().unwrap_or("").trim_end();
        }
        if header.ends_with(']') {
            return Ok(Line::Section(header[1..header.len() - 1].to_string()));
        }
        return Ok(Line::Continuation(line.trim().to_string()));
    }
    if line.starts_with(char::is_whitespace) {
        return Ok(Line::Continuation(line.trim().to_string()));
    }
    let by_equals = line.split_once('=').filter(|(name, _)| !name.contains(':'));
    let (name, value) = by_equals
        .or_else(|| line.split_once(':'))
        .ok_or_else(|| format!("unexpected line: {line:?}"))?;
    Ok(Line::Value(
        name.trim().to_string(),
        value.trim().to_string(),
    ))
}

struct Token {
    section: Option<String>,
    name: Option<String>,
    value: Option<String>,
}

const LINE_BREAKS: [char; 10] = [
    '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
];

fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !LINE_BREAKS.contains(&c) {
            continue;
        }
        lines.push(&text[start..index]);
        start = index + c.len_utf8();
        if c == '\r' && chars.next_if(|&(_, next)| next == '\n').is_some() {
            start += 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut section: Option<String> = None;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, raw) in split_lines(text).into_iter().enumerate() {
        let at = |reason: String| format!("line {}: {reason}", index + 1);
        match classify(raw).map_err(at)? {
            Line::Blank => {}
            Line::Section(name) => {
                if name.is_empty() {
                    return Err(at("empty section name".to_string()));
                }
                section = Some(name);
                tokens.push(Token {
                    section: section.clone(),
                    name: None,
                    value: None,
                });
            }
            Line::Value(name, value) => tokens.push(Token {
                section: section.clone(),
                name: Some(name),
                value: Some(value),
            }),
            Line::Continuation(data) => {
                let last = tokens
                    .last_mut()
                    .filter(|token| token.name.is_some())
                    .ok_or_else(|| at("unexpected value continuation".to_string()))?;
                let value = last.value.get_or_insert_with(String::new);
                if value.is_empty() {
                    *value = data;
                } else {
                    value.push('\n');
                    value.push_str(&data);
                }
            }
        }
    }
    Ok(tokens)
}

pub(crate) fn parse(text: &str) -> Result<Ini, String> {
    let mut sections: Vec<Section> = Vec::new();
    for token in tokenize(text)? {
        let section = token
            .section
            .ok_or_else(|| "no section header defined".to_string())?;
        match (token.name, token.value) {
            (None, _) => {
                if sections.iter().any(|existing| existing.name == section) {
                    return Err(format!("duplicate section {section:?}"));
                }
                sections.push(Section {
                    name: section,
                    entries: Vec::new(),
                });
            }
            (Some(name), value) => {
                let current = sections
                    .last_mut()
                    .ok_or_else(|| "no section header defined".to_string())?;
                if current.entries.iter().any(|(key, _)| *key == name) {
                    return Err(format!("duplicate name {name:?}"));
                }
                current.entries.push((name, value.unwrap_or_default()));
            }
        }
    }
    Ok(Ini { sections })
}
