//! Annotation extraction from graph nodes with display filtering.
//!
//! Converts the postcard-encoded [`Annotations`] bag on a
//! [`FileNode`](soll_graph::FileNode) into a `HashMap<String, serde_json::Value>`
//! for JSON output, applying display filters to control which keys appear.

use std::collections::HashMap;

use soll_core::annotations::Annotations;
use soll_core::GhaJobInfo;

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// Postcard is not self-describing, so this tries a set of common types
/// in order and converts the first successful deserialization to a
/// [`serde_json::Value`]. Entries that fail all attempts are skipped.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        if let Some(val) = postcard_to_json(&entry.value) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Attempts to deserialize postcard bytes into a JSON value by trying
/// common annotation types in order.
///
/// The type hierarchy is ordered from most specific to least specific to
/// avoid ambiguous deserialization. Postcard is not self-describing, so
/// the first successful match wins.
fn postcard_to_json(bytes: &[u8]) -> Option<serde_json::Value> {
    // GhaJobInfo (single) — used by gha.job on CI job nodes.
    if let Ok(v) = postcard::from_bytes::<GhaJobInfo>(bytes) {
        return serde_json::to_value(v).ok();
    }
    // Vec<GhaJobInfo> — used by gha.all_jobs on workflow files.
    if let Ok(v) = postcard::from_bytes::<Vec<GhaJobInfo>>(bytes) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, Vec<String>> — used by gha.needs_graph and gha.job_uses.
    // Must come before HashMap<String, Vec<u8>> because Vec<u8> is strictly
    // more permissive (accepts any bytes, not just valid UTF-8 strings).
    if let Ok(v) = postcard::from_bytes::<HashMap<String, Vec<String>>>(bytes) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, String> — used by rust.kind, rust.visibility, etc.
    // Must come before HashMap<String, Vec<u8>> for the same reason.
    if let Ok(v) = postcard::from_bytes::<HashMap<String, String>>(bytes) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, Vec<u8>> — used by gha.job_hashes on workflow files.
    // Placed after String-based maps because Vec<u8> accepts any byte sequence
    // and would greedily match String-valued maps.
    // Byte vectors are hex-encoded for compact JSON output.
    if let Ok(v) = postcard::from_bytes::<HashMap<String, Vec<u8>>>(bytes) {
        let hex_map: HashMap<String, String> = v
            .into_iter()
            .map(|(k, bytes)| {
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                (k, hex)
            })
            .collect();
        return serde_json::to_value(hex_map).ok();
    }
    // String — used by nextest_filter, module_path, php.namespace, etc.
    if let Ok(v) = postcard::from_bytes::<String>(bytes) {
        return Some(serde_json::Value::String(v));
    }
    // bool
    if let Ok(v) = postcard::from_bytes::<bool>(bytes) {
        return Some(serde_json::Value::Bool(v));
    }
    // Vec<String> — used by gha.affected_jobs, etc.
    if let Ok(v) = postcard::from_bytes::<Vec<String>>(bytes) {
        return serde_json::to_value(v).ok();
    }
    None
}

/// Tests whether an annotation key should be included given the display filter.
fn should_include_key(key: &str, filter: &DisplayFilter) -> bool {
    match filter {
        DisplayFilter::All => true,
        DisplayFilter::Hide(keys) => !keys.iter().any(|k| k == key),
        DisplayFilter::Show(keys) => keys.iter().any(|k| k == key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postcard_to_json_handles_gha_job_info() {
        let info = GhaJobInfo {
            job_key: "build-cli".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec!["scope".to_owned()],
        };
        let bytes = postcard::to_allocvec(&info).unwrap();
        let val = postcard_to_json(&bytes).expect("GhaJobInfo must round-trip");
        assert_eq!(val["jobKey"], "build-cli");
        assert_eq!(val["workflow"], ".github/workflows/ci.yml");
    }

    #[test]
    fn postcard_to_json_handles_string() {
        let s = "package(soll-core) & binary(annotations_tests)".to_owned();
        let bytes = postcard::to_allocvec(&s).unwrap();
        let val = postcard_to_json(&bytes).expect("String must round-trip");
        assert_eq!(
            val,
            serde_json::json!("package(soll-core) & binary(annotations_tests)")
        );
    }

    #[test]
    fn postcard_to_json_handles_hashmap() {
        let mut m = HashMap::new();
        m.insert("annotations".to_owned(), "ModDeclaration".to_owned());
        let bytes = postcard::to_allocvec(&m).unwrap();
        let val = postcard_to_json(&bytes).expect("HashMap must round-trip");
        assert_eq!(val["annotations"], "ModDeclaration");
    }
}
