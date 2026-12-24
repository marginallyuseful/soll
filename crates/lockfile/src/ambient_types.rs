use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use soll_core::jsonc::strip_jsonc;

const TYPES_SCOPE: &str = "@types/";
const MAX_EXTENDS_DEPTH: usize = 10;

type Read<'a> = &'a dyn Fn(&Path) -> Option<String>;

enum Declared {
    Absent,
    Listed(BTreeSet<String>),
    Unreadable,
}

pub(crate) fn ambient_names(
    dir: &str,
    names: &BTreeSet<String>,
    read_base: Read,
    read_current: Read,
) -> BTreeSet<String> {
    let tsconfig = Path::new(dir).join("tsconfig.json");
    let tsconfig = tsconfig.display().to_string();
    let declared = [
        declared_types(&tsconfig, read_current, 0),
        declared_types(&tsconfig, read_base, 0),
    ];
    names
        .iter()
        .filter(|name| {
            name.starts_with(TYPES_SCOPE)
                || declared.iter().any(|declared| match declared {
                    Declared::Absent => false,
                    Declared::Unreadable => true,
                    Declared::Listed(packages) => {
                        packages.iter().any(|package| names_package(name, package))
                    }
                })
        })
        .cloned()
        .collect()
}

fn declared_types(path: &str, read: Read, depth: usize) -> Declared {
    if depth > MAX_EXTENDS_DEPTH {
        return Declared::Unreadable;
    }
    let Some(text) = read(Path::new(path)) else {
        return Declared::Absent;
    };
    let Some(config) = parse_config(&text) else {
        return Declared::Unreadable;
    };
    match config.get("compilerOptions").and_then(|o| o.get("types")) {
        Some(Value::Array(entries)) => Declared::Listed(
            entries
                .iter()
                .filter_map(Value::as_str)
                .filter(|entry| !is_path(entry))
                .map(package_of)
                .collect(),
        ),
        Some(_) => Declared::Unreadable,
        None => inherited_types(path, &config, read, depth),
    }
}

fn inherited_types(path: &str, config: &Value, read: Read, depth: usize) -> Declared {
    let mut packages = BTreeSet::new();
    for entry in extends_entries(config).into_iter().rev() {
        if !is_path(entry) {
            packages.insert(package_of(entry));
            continue;
        }
        let directory = Path::new(path).parent().unwrap_or(Path::new(""));
        let Some(next) = resolve_relative(directory, &with_json_suffix(entry)) else {
            continue;
        };
        match declared_types(&next, read, depth + 1) {
            Declared::Absent => {}
            Declared::Listed(found) => {
                packages.extend(found);
                return Declared::Listed(packages);
            }
            Declared::Unreadable => return Declared::Unreadable,
        }
    }
    if packages.is_empty() {
        Declared::Absent
    } else {
        Declared::Listed(packages)
    }
}

fn parse_config(text: &str) -> Option<Value> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str::<Value>(&strip_jsonc(text)).ok()? {
        config @ Value::Object(_) => Some(config),
        _ => None,
    }
}

fn extends_entries(config: &Value) -> Vec<&str> {
    match config.get("extends") {
        Some(Value::String(entry)) => vec![entry.as_str()],
        Some(Value::Array(entries)) => entries.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn is_path(entry: &str) -> bool {
    entry.starts_with('.') || entry.starts_with('/')
}

fn with_json_suffix(entry: &str) -> String {
    if entry.ends_with(".json") {
        entry.to_string()
    } else {
        format!("{entry}.json")
    }
}

fn resolve_relative(directory: &Path, relative: &str) -> Option<String> {
    let mut resolved = PathBuf::new();
    for component in directory.join(relative).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => resolved.push(part),
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(resolved.display().to_string())
}

fn package_of(entry: &str) -> String {
    let segments = if entry.starts_with('@') { 2 } else { 1 };
    entry
        .splitn(segments + 1, '/')
        .take(segments)
        .collect::<Vec<_>>()
        .join("/")
}

fn names_package(name: &str, package: &str) -> bool {
    if name == package {
        return true;
    }
    let types_name = match package.strip_prefix('@') {
        Some(scoped) => format!("{TYPES_SCOPE}{}", scoped.replacen('/', "__", 1)),
        None => format!("{TYPES_SCOPE}{package}"),
    };
    name == types_name
}
