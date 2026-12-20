use crate::odb::GitOdb;
use crate::types::ObjectKind;
use crate::util::{bytes_to_hex, hex_to_bytes};

const MIN_ABBREVIATION_LEN: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevError {
    pub reason: String,
}

impl std::fmt::Display for RevError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for RevError {}

fn fail<T>(reason: String) -> Result<T, RevError> {
    Err(RevError { reason })
}

enum Step {
    Parent(usize),
    Ancestor(usize),
}

pub(crate) fn resolve_rev(odb: &GitOdb, spec: &str) -> Result<[u8; 20], RevError> {
    let split_at = spec.find(['^', '~']).unwrap_or(spec.len());
    let (name, suffix) = spec.split_at(split_at);
    let mut oid = resolve_name(odb, name)?;
    for (part, step) in parse_suffix(suffix)? {
        oid = apply_step(odb, spec, &oid, &part, step)?;
    }
    Ok(oid)
}

fn resolve_name(odb: &GitOdb, name: &str) -> Result<[u8; 20], RevError> {
    if name.is_empty() {
        return fail("empty revision before the suffix".to_string());
    }
    if let Some(oid) = resolve_ref_name(odb, name) {
        return Ok(oid);
    }
    if let Some(oid) = hex_to_bytes(name) {
        return Ok(oid);
    }
    let is_hex = name.bytes().all(|b| b.is_ascii_hexdigit());
    if is_hex && (MIN_ABBREVIATION_LEN..40).contains(&name.len()) {
        let matches = odb.find_oids_by_prefix(&name.to_ascii_lowercase());
        return match matches.as_slice() {
            [only] => Ok(*only),
            [] => fail(format!("cannot resolve '{name}'")),
            _ => fail(format!("abbreviated SHA '{name}' is ambiguous")),
        };
    }
    fail(format!("cannot resolve '{name}'"))
}

fn resolve_ref_name(odb: &GitOdb, name: &str) -> Option<[u8; 20]> {
    [
        name.to_string(),
        format!("refs/heads/{name}"),
        format!("refs/tags/{name}"),
        format!("refs/remotes/{name}"),
    ]
    .iter()
    .find_map(|candidate| odb.resolve_ref(candidate))
}

fn parse_suffix(suffix: &str) -> Result<Vec<(String, Step)>, RevError> {
    let mut steps = Vec::new();
    let mut rest = suffix;
    while let Some(marker) = rest.chars().next() {
        let after_marker = &rest[1..];
        let end = after_marker.find(['^', '~']).map_or(rest.len(), |i| i + 1);
        let part = &rest[..end];
        let digits = &part[1..];
        let count = if digits.is_empty() {
            1
        } else {
            match digits.parse::<usize>() {
                Ok(n) => n,
                Err(_) => return fail(format!("invalid suffix '{part}'")),
            }
        };
        let step = if marker == '^' {
            Step::Parent(count)
        } else {
            Step::Ancestor(count)
        };
        steps.push((part.to_string(), step));
        rest = &rest[end..];
    }
    Ok(steps)
}

fn parents_of(odb: &GitOdb, spec: &str, oid: &[u8; 20]) -> Result<Vec<[u8; 20]>, RevError> {
    let hex = bytes_to_hex(oid);
    let Some(object) = odb.read_object(oid) else {
        return fail(format!("cannot read object {hex} while resolving '{spec}'"));
    };
    if object.kind != ObjectKind::Commit {
        return fail(format!("{hex} is not a commit, resolving '{spec}'"));
    }
    match crate::commit::parse_commit(&object.data) {
        Some(info) => Ok(info.parents),
        None => fail(format!("malformed commit {hex} while resolving '{spec}'")),
    }
}

fn apply_step(
    odb: &GitOdb,
    spec: &str,
    oid: &[u8; 20],
    part: &str,
    step: Step,
) -> Result<[u8; 20], RevError> {
    match step {
        Step::Parent(0) => {
            parents_of(odb, spec, oid)?;
            Ok(*oid)
        }
        Step::Parent(n) => {
            let parents = parents_of(odb, spec, oid)?;
            match parents.get(n - 1) {
                Some(parent) => Ok(*parent),
                None => fail(format!(
                    "'{part}' does not exist: commit {} has {} parent(s), resolving '{spec}'",
                    &bytes_to_hex(oid)[..12],
                    parents.len()
                )),
            }
        }
        Step::Ancestor(n) => {
            let mut current = *oid;
            for _ in 0..n {
                match parents_of(odb, spec, &current)?.first() {
                    Some(parent) => current = *parent,
                    None => {
                        return fail(format!(
                            "'{part}' goes past the root commit, resolving '{spec}'"
                        ))
                    }
                }
            }
            Ok(current)
        }
    }
}
