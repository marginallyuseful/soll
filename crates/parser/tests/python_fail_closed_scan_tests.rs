use std::fs;
use std::path::Path;

const SCANNED_FILES: [&str; 1] = ["src/python/writes.rs"];
const DEPTH_CUT: &str = "depth > MAX_DEPTH";
const FAIL_CLOSED_VALUES: [&str; 2] = ["true", "Some(Vec::new())"];
const MIN_CUTS_IN_WRITES: usize = 3;
const SCANNED_FUNCTIONS: [(&str, &str); 3] = [
    ("src/python/paths.rs", "is_path_like"),
    ("src/python/paths.rs", "is_resources_files"),
    ("src/python/values.rs", "is_string_shaped"),
];

struct Cut {
    line: usize,
    text: String,
    returned: Option<String>,
}

fn is_depth_cut(trimmed: &str) -> bool {
    trimmed.starts_with("if ") && trimmed.contains("depth > ")
}

fn returned_value(block: &[&str]) -> Option<String> {
    for line in block {
        let trimmed = line.trim();
        if trimmed == "}" {
            return None;
        }
        if let Some(value) = trimmed.strip_prefix("return ") {
            return Some(value.trim_end_matches(';').trim().to_string());
        }
    }
    None
}

fn depth_cuts(source: &str) -> Vec<Cut> {
    let lines: Vec<&str> = source.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| is_depth_cut(line.trim()))
        .map(|(index, line)| Cut {
            line: index + 1,
            text: line.trim().to_string(),
            returned: returned_value(&lines[index + 1..]),
        })
        .collect()
}

fn is_function_start(trimmed: &str) -> bool {
    trimmed.starts_with("fn ") || (trimmed.starts_with("pub") && trimmed.contains(" fn "))
}

fn function_body<'s>(source: &'s str, name: &str) -> Option<(usize, String)> {
    let lines: Vec<&'s str> = source.lines().collect();
    let signature = format!("fn {name}(");
    let start = lines.iter().position(|line| line.contains(&signature))?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| is_function_start(line.trim_start()))
        .map_or(lines.len(), |offset| start + 1 + offset);
    Some((start, lines[start..end].join("\n")))
}

fn function_violations(file: &str, source: &str, name: &str) -> Vec<String> {
    let Some((start, body)) = function_body(source, name) else {
        return vec![format!("{file}: found no function `{name}`")];
    };
    if depth_cuts(&body).is_empty() {
        return vec![format!("{file}: `{name}` has no depth cut")];
    }
    violations_from(file, &body, start)
}

fn violations(file: &str, source: &str) -> Vec<String> {
    violations_from(file, source, 0)
}

fn violations_from(file: &str, source: &str, first_line: usize) -> Vec<String> {
    let allowed = FAIL_CLOSED_VALUES.join(", ");
    let mut found = Vec::new();
    for cut in depth_cuts(source) {
        let location = format!("{file}:{}", first_line + cut.line);
        if !cut.text.contains(DEPTH_CUT) {
            found.push(format!(
                "{location}: the cut `{}` must use `{DEPTH_CUT}`",
                cut.text
            ));
        }
        match cut.returned {
            Some(value) if FAIL_CLOSED_VALUES.contains(&value.as_str()) => {}
            Some(value) => found.push(format!(
                "{location}: the cut returns `{value}`; return one of the fail-closed values: {allowed}"
            )),
            None => found.push(format!(
                "{location}: the cut has no return; return one of the fail-closed values: {allowed}"
            )),
        }
    }
    found
}

#[test]
fn detector_flags_a_fail_open_cut_and_a_cut_without_max_depth() {
    let source = "fn a(depth: usize) -> bool {\n    if depth > MAX_DEPTH {\n        return false;\n    }\n    true\n}\n\
fn b(depth: usize) -> Option<Vec<u8>> {\n    if depth > MAX_DEPTH {\n        return None;\n    }\n    None\n}\n\
fn c(depth: usize) -> bool {\n    if depth > 99 {\n        return true;\n    }\n    false\n}\n";

    let found = violations("sample.rs", source);

    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found[0].starts_with("sample.rs:2: the cut returns `false`"));
    assert!(found[1].starts_with("sample.rs:8: the cut returns `None`"));
    assert!(found[2].starts_with("sample.rs:14: the cut `if depth > 99 {` must use"));
}

#[test]
fn detector_accepts_the_fail_closed_cuts() {
    let source = "fn a(depth: usize) -> bool {\n    if depth > MAX_DEPTH {\n        return true;\n    }\n    false\n}\n\
fn b(depth: usize) -> Option<Vec<u8>> {\n    if depth > MAX_DEPTH {\n        return Some(Vec::new());\n    }\n    None\n}\n";

    assert!(violations("sample.rs", source).is_empty());
}

#[test]
fn python_write_walks_fail_closed_at_each_depth_cut() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in SCANNED_FILES {
        let source = fs::read_to_string(root.join(file)).unwrap();
        let cut_count = source.matches(DEPTH_CUT).count();
        assert!(
            cut_count >= MIN_CUTS_IN_WRITES,
            "{file}: found {cut_count} lines with `{DEPTH_CUT}`; expected at least {MIN_CUTS_IN_WRITES}"
        );

        let found = violations(&format!("crates/parser/{file}"), &source);

        assert!(
            found.is_empty(),
            "a Python parser walk that decides a site must fail closed at a depth cut:\n{}",
            found.join("\n")
        );
    }
}

#[test]
fn detector_scans_only_the_named_function() {
    let source = "fn resolve(depth: usize) -> Option<u8> {\n    if depth > MAX_DEPTH {\n        return None;\n    }\n    None\n}\n\
fn decide(depth: usize) -> bool {\n    if depth > MAX_DEPTH {\n        return false;\n    }\n    true\n}\n";

    assert_eq!(
        function_violations("sample.rs", source, "decide"),
        vec!["sample.rs:8: the cut returns `false`; return one of the fail-closed values: true, Some(Vec::new())".to_string()]
    );
    assert_eq!(
        function_violations("sample.rs", source, "resolve"),
        vec!["sample.rs:2: the cut returns `None`; return one of the fail-closed values: true, Some(Vec::new())".to_string()]
    );
    assert_eq!(
        function_violations("sample.rs", source, "missing"),
        vec!["sample.rs: found no function `missing`".to_string()]
    );
}

#[test]
fn python_read_walks_that_decide_a_site_fail_closed_at_the_depth_cut() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found: Vec<String> = SCANNED_FUNCTIONS
        .iter()
        .flat_map(|(file, name)| {
            let source = fs::read_to_string(root.join(file)).unwrap();
            function_violations(&format!("crates/parser/{file}"), &source, name)
        })
        .collect();

    assert!(
        found.is_empty(),
        "a Python parser walk that decides a site must fail closed at a depth cut:\n{}",
        found.join("\n")
    );
}
