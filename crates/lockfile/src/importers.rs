use std::collections::{BTreeMap, BTreeSet};

use serde_yaml::{Mapping, Value};

use crate::parsers::pnpm::split_documents;
use crate::yaml::read_documents;

const DEPENDENCY_GROUPS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];
const SECTIONS: [&str; 2] = ["importers", "projects"];
const LINK_PREFIXES: [&str; 4] = ["link:", "file:", "workspace:", "portal:"];

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ImporterDiff {
    pub(crate) dir: String,
    pub(crate) names: BTreeSet<String>,
    pub(crate) unattributed: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectDiff {
    pub(crate) importers: Vec<ImporterDiff>,
    pub(crate) other_changed: bool,
}

pub(crate) fn diff_importers(base: &str, current: &str) -> Option<ProjectDiff> {
    let base_document = split_documents(read_documents(base).ok()?).1;
    let current_document = split_documents(read_documents(current).ok()?).1;
    let base = importers_of(&base_document)?;
    let current = importers_of(&current_document)?;
    let empty = Mapping::new();
    let dirs: BTreeSet<&str> = base.keys().chain(current.keys()).copied().collect();
    let importers = dirs
        .into_iter()
        .map(|dir| {
            diff_importer(
                dir,
                base.get(dir).copied().unwrap_or(&empty),
                current.get(dir).copied().unwrap_or(&empty),
            )
        })
        .filter(|diff| !diff.names.is_empty() || !diff.unattributed.is_empty())
        .collect();
    Some(ProjectDiff {
        importers,
        other_changed: differs_outside_importers(&base_document, &current_document),
    })
}

fn differs_outside_importers(base: &Value, current: &Value) -> bool {
    let (Value::Mapping(base), Value::Mapping(current)) = (base, current) else {
        return base != current;
    };
    let outside = |mapping: &Mapping| {
        mapping
            .iter()
            .filter(|(key, _)| !key.as_str().is_some_and(|key| SECTIONS.contains(&key)))
            .count()
    };
    outside(base) != outside(current)
        || base.iter().any(|(key, value)| {
            !key.as_str().is_some_and(|key| SECTIONS.contains(&key))
                && current.get(key) != Some(value)
        })
}

fn importers_of(document: &Value) -> Option<BTreeMap<&str, &Mapping>> {
    let mut importers = BTreeMap::new();
    let Some(Value::Mapping(entries)) = SECTIONS.iter().find_map(|section| document.get(section))
    else {
        return Some(importers);
    };
    for (key, value) in entries {
        match value {
            Value::Mapping(entry) => importers.insert(key.as_str()?, entry),
            Value::Null => continue,
            _ => return None,
        };
    }
    Some(importers)
}

fn diff_importer(dir: &str, base: &Mapping, current: &Mapping) -> ImporterDiff {
    let empty = Mapping::new();
    let mut diff = ImporterDiff {
        dir: dir.to_string(),
        ..ImporterDiff::default()
    };
    for group in DEPENDENCY_GROUPS {
        let base = group_of(base, group, &empty);
        let current = group_of(current, group, &empty);
        for name in keys_of(base, current) {
            let (old, new) = (base.get(name), current.get(name));
            if old == new {
                continue;
            }
            if old.is_some_and(is_link) || new.is_some_and(is_link) {
                diff.unattributed.push(format!("workspace link {name}"));
            } else {
                diff.names.insert(name.to_string());
            }
        }
    }
    for field in keys_of(base, current) {
        if !DEPENDENCY_GROUPS.contains(&field) && base.get(field) != current.get(field) {
            diff.unattributed.push(format!("field {field}"));
        }
    }
    diff.unattributed.sort();
    diff.unattributed.dedup();
    diff
}

fn group_of<'a>(importer: &'a Mapping, group: &str, empty: &'a Mapping) -> &'a Mapping {
    match importer.get(group) {
        Some(Value::Mapping(entries)) => entries,
        _ => empty,
    }
}

fn keys_of<'a>(base: &'a Mapping, current: &'a Mapping) -> BTreeSet<&'a str> {
    base.keys()
        .chain(current.keys())
        .filter_map(Value::as_str)
        .collect()
}

fn is_link(entry: &Value) -> bool {
    let has_link_prefix = |value: &Value| {
        value
            .as_str()
            .is_some_and(|text| LINK_PREFIXES.iter().any(|prefix| text.starts_with(prefix)))
    };
    has_link_prefix(entry)
        || ["specifier", "version"]
            .iter()
            .any(|key| entry.get(key).is_some_and(has_link_prefix))
}
