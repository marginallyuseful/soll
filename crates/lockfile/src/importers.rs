use std::collections::{BTreeMap, BTreeSet};

use serde_yaml::{Mapping, Value};

use crate::parsers::pnpm::split_documents;
use crate::yaml::read_documents;

const DEPENDENCY_GROUPS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];
const LINK_PREFIXES: [&str; 4] = ["link:", "file:", "workspace:", "portal:"];

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ImporterDiff {
    pub(crate) dir: String,
    pub(crate) names: BTreeSet<String>,
    pub(crate) unattributed: Vec<String>,
}

pub(crate) fn diff_importers(base: &str, current: &str) -> Option<Vec<ImporterDiff>> {
    let base = split_documents(read_documents(base).ok()?).1;
    let current = split_documents(read_documents(current).ok()?).1;
    let base = importers_of(&base)?;
    let current = importers_of(&current)?;
    let empty = Mapping::new();
    let dirs: BTreeSet<&str> = base.keys().chain(current.keys()).copied().collect();
    Some(
        dirs.into_iter()
            .map(|dir| {
                diff_importer(
                    dir,
                    base.get(dir).copied().unwrap_or(&empty),
                    current.get(dir).copied().unwrap_or(&empty),
                )
            })
            .filter(|diff| !diff.names.is_empty() || !diff.unattributed.is_empty())
            .collect(),
    )
}

fn importers_of(document: &Value) -> Option<BTreeMap<&str, &Mapping>> {
    let mut importers = BTreeMap::new();
    let Some(Value::Mapping(entries)) = document.get("importers") else {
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
    ["specifier", "version"].iter().any(|key| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|text| LINK_PREFIXES.iter().any(|prefix| text.starts_with(prefix)))
    })
}
