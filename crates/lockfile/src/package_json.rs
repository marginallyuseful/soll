use std::collections::BTreeSet;

use serde_json::{Map, Value};
use soll_core::json::{entries_in_specified_file_order, sorted_entries};

const DEPENDENCY_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

const RESOLUTION_FIELDS: [&str; 16] = [
    "name",
    "exports",
    "main",
    "module",
    "types",
    "typings",
    "imports",
    "type",
    "browser",
    "bin",
    "workspaces",
    "packageManager",
    "pnpm",
    "overrides",
    "resolutions",
    "sideEffects",
];

#[derive(Debug, Default)]
pub(crate) struct PackageJsonChange {
    pub(crate) dependencies: BTreeSet<String>,
    pub(crate) resolution_fields: Vec<&'static str>,
}

pub(crate) fn diff_package_json(base: &str, current: &str) -> Option<PackageJsonChange> {
    let base = parse_object(base)?;
    let current = parse_object(current)?;
    let mut change = PackageJsonChange::default();
    for field in DEPENDENCY_FIELDS {
        collect_changed_dependencies(
            dependency_section(&base, field)?,
            dependency_section(&current, field)?,
            &mut change.dependencies,
        );
    }
    for field in RESOLUTION_FIELDS {
        if !same_in_order(base.get(field), current.get(field)) {
            change.resolution_fields.push(field);
        }
    }
    Some(change)
}

fn parse_object(content: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(content).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn dependency_section<'a>(
    manifest: &'a Map<String, Value>,
    field: &str,
) -> Option<Option<&'a Map<String, Value>>> {
    match manifest.get(field) {
        None => Some(None),
        Some(Value::Object(section)) => Some(Some(section)),
        Some(_) => None,
    }
}

fn collect_changed_dependencies(
    base: Option<&Map<String, Value>>,
    current: Option<&Map<String, Value>>,
    changed: &mut BTreeSet<String>,
) {
    let empty = Map::new();
    let base = base.unwrap_or(&empty);
    let current = current.unwrap_or(&empty);
    for (name, version) in sorted_entries(base) {
        if current.get(name) != Some(version) {
            changed.insert(name.clone());
        }
    }
    for (name, _) in sorted_entries(current) {
        if !base.contains_key(name) {
            changed.insert(name.clone());
        }
    }
}

fn same_in_order(base: Option<&Value>, current: Option<&Value>) -> bool {
    match (base, current) {
        (None, None) => true,
        (Some(base), Some(current)) => values_equal_in_order(base, current),
        _ => false,
    }
}

fn values_equal_in_order(base: &Value, current: &Value) -> bool {
    match (base, current) {
        (Value::Object(base), Value::Object(current)) => {
            base.len() == current.len()
                && entries_in_specified_file_order(base)
                    .zip(entries_in_specified_file_order(current))
                    .all(|((base_key, base_value), (current_key, current_value))| {
                        base_key == current_key && values_equal_in_order(base_value, current_value)
                    })
        }
        (Value::Array(base), Value::Array(current)) => {
            base.len() == current.len()
                && base
                    .iter()
                    .zip(current)
                    .all(|(base, current)| values_equal_in_order(base, current))
        }
        _ => base == current,
    }
}
