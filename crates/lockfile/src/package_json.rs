use std::collections::BTreeSet;

use serde_json::{Map, Value};
use soll_core::json::{entries_in_specified_file_order, sorted_entries};

const DEPENDENCY_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

const LINK_SPEC_PREFIXES: [&str; 4] = ["workspace:", "link:", "file:", "portal:"];

const INERT_FIELDS: [&str; 11] = [
    "version",
    "description",
    "keywords",
    "license",
    "author",
    "contributors",
    "repository",
    "homepage",
    "bugs",
    "funding",
    "private",
];

#[derive(Debug, Default)]
pub(crate) struct PackageJsonChange {
    pub(crate) dependencies: BTreeSet<String>,
    pub(crate) package_names: BTreeSet<String>,
    pub(crate) workspace_links: BTreeSet<String>,
    pub(crate) changed_fields: Vec<String>,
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
            &mut change.workspace_links,
        );
    }
    let fields: BTreeSet<&String> = sorted_entries(&base)
        .into_iter()
        .chain(sorted_entries(&current))
        .map(|(name, _)| name)
        .collect();
    if base.get("name") != current.get("name") {
        let names = [base.get("name"), current.get("name")];
        for name in names.into_iter().flatten().filter_map(Value::as_str) {
            change.package_names.insert(name.to_string());
        }
    }
    for field in fields {
        let tracked =
            !DEPENDENCY_FIELDS.contains(&field.as_str()) && !INERT_FIELDS.contains(&field.as_str());
        if tracked && !same_in_order(base.get(field), current.get(field)) {
            change.changed_fields.push(field.clone());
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
    links: &mut BTreeSet<String>,
) {
    let empty = Map::new();
    let base = base.unwrap_or(&empty);
    let current = current.unwrap_or(&empty);
    let mut record = |name: &String| {
        let is_link = [base.get(name), current.get(name)]
            .into_iter()
            .flatten()
            .any(is_link_spec);
        if is_link {
            links.insert(name.clone());
        } else {
            changed.insert(name.clone());
        }
    };
    for (name, version) in sorted_entries(base) {
        if current.get(name) != Some(version) {
            record(name);
        }
    }
    for (name, _) in sorted_entries(current) {
        if !base.contains_key(name) {
            record(name);
        }
    }
}

fn is_link_spec(spec: &Value) -> bool {
    spec.as_str().is_some_and(|spec| {
        LINK_SPEC_PREFIXES
            .iter()
            .any(|prefix| spec.starts_with(prefix))
    })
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
