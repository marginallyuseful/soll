use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const CANONICAL_MODULE: &str = "crates/core/src/json.rs";
const EXEMPT_CRATES: [&str; 1] = ["xtask"];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn production_part(source: &str) -> String {
    let mut production = Vec::new();
    let mut in_test_item = false;
    let mut item_started = false;
    for line in source.lines() {
        if in_test_item {
            let is_declaration_only = !item_started && line.trim_end().ends_with(';');
            item_started = true;
            in_test_item = line != "}" && !is_declaration_only;
            continue;
        }
        if line == "#[cfg(test)]" {
            in_test_item = true;
            item_started = false;
            continue;
        }
        production.push(line);
    }
    production.join("\n")
}

fn identifier_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let start = text.find(marker)? + marker.len();
    let rest = text[start..]
        .trim_start_matches("ref ")
        .trim_start_matches("mut ");
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let name = &rest[..end];
    (!name.is_empty()).then_some(name)
}

fn names_bound_to_a_map(source: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    for line in source.lines() {
        if let Some(index) = line.find("Map<String, ") {
            let before = line[..index]
                .trim_end_matches("serde_json::")
                .trim_end_matches(|c: char| c == ':' || c == ' ' || c == '&')
                .trim_end_matches("mut")
                .trim_end_matches(|c: char| c == ' ' || c == '&');
            let name: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if !name.is_empty() && !before.ends_with("->") && !before.ends_with('<') {
                names.insert(name);
            }
        }
        if let Some(name) = identifier_after(line, "Object(") {
            names.insert(name.to_string());
        }
        if line.contains("as_object") {
            for marker in ["let Some(", "Some(", "let "] {
                if let Some(name) = identifier_after(line, marker) {
                    names.insert(name.to_string());
                    break;
                }
            }
        }
    }
    names
}

fn iterated_name(expression: &str) -> &str {
    let expression = expression
        .trim()
        .trim_start_matches('&')
        .trim_start_matches("mut ")
        .trim();
    expression
        .rsplit('.')
        .next()
        .unwrap_or(expression)
        .trim_end_matches("()")
}

fn map_iterations(source: &str) -> Vec<(usize, String)> {
    let production = production_part(source);
    let names = names_bound_to_a_map(&production);
    let mut found = Vec::new();
    for (index, line) in production.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("for ") {
            if let Some((_, iterable)) = rest.split_once(" in ") {
                let iterable = iterable.trim_end_matches('{').trim();
                let name = iterated_name(iterable);
                let direct =
                    iterable.contains("as_object()") || iterable.contains("as_object_mut()");
                if direct || names.contains(name) {
                    found.push((index + 1, trimmed.to_string()));
                }
            }
        }
        for name in &names {
            if trimmed.contains(&format!("{name}.into_iter()")) {
                found.push((index + 1, trimmed.to_string()));
            }
        }
    }
    found
}

#[test]
fn detector_flags_the_for_loop_forms_over_a_map() {
    let source = "fn a(map: &serde_json::Map<String, Value>) {\n    for (k, v) in map {\n    }\n}\n\
fn b(v: &Value) {\n    if let Value::Object(obj) = v {\n        for (k, v) in &obj {\n        }\n    }\n}\n\
fn c(v: &Value) {\n    for (k, v) in v.as_object().unwrap() {\n    }\n}\n\
fn d(v: &Value) {\n    let Some(obj) = v.as_object() else { return };\n    let all = obj.into_iter();\n}\n";

    let lines: Vec<usize> = map_iterations(source).into_iter().map(|(n, _)| n).collect();

    assert_eq!(lines, [2, 7, 12, 17]);
}

#[test]
fn detector_ignores_loops_over_arrays() {
    let source = "fn a(items: &[Value], map: &Map<String, Value>) {\n    for item in items {\n    }\n    for item in items.iter() {\n    }\n}\n";

    assert!(map_iterations(source).is_empty());
}

#[test]
fn no_production_code_loops_over_a_serde_json_map() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut sources = Vec::new();
    for entry in fs::read_dir(workspace.join("crates")).unwrap() {
        let krate = entry.unwrap().path();
        let name = krate.file_name().unwrap().to_string_lossy().into_owned();
        if EXEMPT_CRATES.contains(&name.as_str()) || !krate.join("src").is_dir() {
            continue;
        }
        rust_sources(&krate.join("src"), &mut sources);
    }
    assert!(sources.len() > 100, "found only {} sources", sources.len());

    let mut violations = Vec::new();
    for path in sources {
        let relative = path
            .strip_prefix(&workspace)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if relative.ends_with(CANONICAL_MODULE.trim_start_matches("crates/core/"))
            && relative.starts_with("crates/core/")
        {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for (line, text) in map_iterations(&source) {
            violations.push(format!("{relative}:{line}: {text}"));
        }
    }

    assert!(
        violations.is_empty(),
        "iterate a serde_json::Map with soll_core::json::sorted_entries or entries_in_specified_file_order:\n{}",
        violations.join("\n")
    );
}
