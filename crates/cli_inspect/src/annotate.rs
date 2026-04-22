//! Annotation extraction from graph nodes with display filtering.
//!
//! Converts the postcard-encoded [`Annotations`] bag on a
//! [`FileNode`](soll_graph::FileNode) into a `HashMap<String, serde_json::Value>`
//! for JSON output, applying display filters to control which keys appear.
//!
//! ## Key-aware deserialization
//!
//! Postcard is not self-describing — the same bytes can decode as multiple
//! unrelated types (e.g. a `HashMap<String, Vec<String>>` can greedily
//! parse as a `GhaJobInfo`). To avoid ambiguity, annotations whose key is
//! registered in [`postcard_to_json_keyed`] are deserialized with the
//! exact expected type. Unknown keys fall back to the legacy type-guessing
//! path in [`postcard_to_json_guess`].

use std::collections::HashMap;

use soll_core::annotations::{Annotations, TypeTag};
use soll_core::gha::{
    GHA_AFFECTED_JOBS, GHA_ALL_JOBS, GHA_JOB, GHA_JOB_HASHES, GHA_JOB_USES, GHA_NEEDS_GRAPH,
};
use soll_core::GhaJobInfo;

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// For each entry, tries key-aware deserialization first (see
/// [`postcard_to_json_keyed`]), then falls back to type-guessing.
/// Entries that fail all attempts are silently skipped.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        let val = postcard_to_json_keyed(&entry.key, &entry.value)
            .or_else(|| postcard_to_json_guess(&entry.value));
        if let Some(val) = val {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Deserializes postcard bytes using the known type for a given annotation key.
///
/// Returns `Some` for keys with a registered type, `None` for unknown keys
/// (callers should fall back to [`postcard_to_json_guess`]).
///
/// Annotation values written by [`Annotations::set`] are prefixed with a
/// 1-byte [`TypeTag`] discriminant. This function strips the tag before
/// deserializing the postcard payload.
fn postcard_to_json_keyed(key: &str, bytes: &[u8]) -> Option<serde_json::Value> {
    let payload = strip_type_tag(bytes);
    match key {
        k if k == GHA_JOB.name => try_deser::<GhaJobInfo>(payload),
        k if k == GHA_ALL_JOBS.name => try_deser::<Vec<GhaJobInfo>>(payload),
        k if k == GHA_NEEDS_GRAPH.name || k == GHA_JOB_USES.name => {
            try_deser::<HashMap<String, Vec<String>>>(payload)
        }
        k if k == GHA_JOB_HASHES.name => {
            let v: HashMap<String, Vec<u8>> = postcard::from_bytes(payload).ok()?;
            let hex_map: HashMap<String, String> = v
                .into_iter()
                .map(|(k, bytes)| {
                    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    (k, hex)
                })
                .collect();
            serde_json::to_value(hex_map).ok()
        }
        k if k == GHA_AFFECTED_JOBS.name => try_deser::<Vec<String>>(payload),
        _ => None,
    }
}

/// Helper: deserialize postcard bytes as `T` and convert to JSON.
fn try_deser<T: serde::de::DeserializeOwned + serde::Serialize>(
    bytes: &[u8],
) -> Option<serde_json::Value> {
    let v: T = postcard::from_bytes(bytes).ok()?;
    serde_json::to_value(v).ok()
}

/// Strips the leading [`TypeTag`] byte from annotation value bytes.
///
/// Typed annotations written by [`Annotations::set`] are prefixed with a
/// 1-byte discriminant. This helper strips that prefix so the remaining
/// bytes can be fed to `postcard::from_bytes`. Returns the full slice
/// unchanged if the first byte is not a valid `TypeTag` (legacy data).
fn strip_type_tag(bytes: &[u8]) -> &[u8] {
    match bytes.split_first() {
        Some((&tag, rest)) if TypeTag::from_u8(tag).is_some() => rest,
        _ => bytes,
    }
}

/// Fallback: guess the type by trying common annotation types in order.
///
/// Used only for annotation keys that are not registered in
/// [`postcard_to_json_keyed`]. The ordering is a best-effort heuristic —
/// add new keys to the keyed path instead of relying on this.
///
/// Strips the leading [`TypeTag`] byte before attempting deserialization,
/// since all annotations are now written via the typed API.
fn postcard_to_json_guess(bytes: &[u8]) -> Option<serde_json::Value> {
    let payload = strip_type_tag(bytes);
    // GhaJobInfo (single) — used by gha.job on CI job nodes.
    if let Ok(v) = postcard::from_bytes::<GhaJobInfo>(payload) {
        return serde_json::to_value(v).ok();
    }
    // Vec<GhaJobInfo> — used by gha.all_jobs on workflow files.
    if let Ok(v) = postcard::from_bytes::<Vec<GhaJobInfo>>(payload) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, Vec<String>> — used by gha.needs_graph and gha.job_uses.
    if let Ok(v) = postcard::from_bytes::<HashMap<String, Vec<String>>>(payload) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, String> — used by rust.kind, rust.visibility, etc.
    if let Ok(v) = postcard::from_bytes::<HashMap<String, String>>(payload) {
        return serde_json::to_value(v).ok();
    }
    // HashMap<String, Vec<u8>> — used by gha.job_hashes on workflow files.
    if let Ok(v) = postcard::from_bytes::<HashMap<String, Vec<u8>>>(payload) {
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
    if let Ok(v) = postcard::from_bytes::<String>(payload) {
        return Some(serde_json::Value::String(v));
    }
    // bool
    if let Ok(v) = postcard::from_bytes::<bool>(payload) {
        return Some(serde_json::Value::Bool(v));
    }
    // Vec<String> — used by gha.affected_jobs, etc.
    if let Ok(v) = postcard::from_bytes::<Vec<String>>(payload) {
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
    use soll_core::gha::{
        GHA_AFFECTED_JOBS, GHA_ALL_JOBS, GHA_JOB, GHA_JOB_HASHES, GHA_JOB_USES, GHA_NEEDS_GRAPH,
    };

    #[test]
    fn guess_handles_gha_job_info() {
        let info = GhaJobInfo {
            job_key: "build-cli".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec!["scope".to_owned()],
        };
        let bytes = postcard::to_allocvec(&info).unwrap();
        let val = postcard_to_json_guess(&bytes).expect("GhaJobInfo must round-trip");
        assert_eq!(val["jobKey"], "build-cli");
        assert_eq!(val["workflow"], ".github/workflows/ci.yml");
    }

    #[test]
    fn guess_handles_string() {
        let s = "package(soll-core) & binary(annotations_tests)".to_owned();
        let bytes = postcard::to_allocvec(&s).unwrap();
        let val = postcard_to_json_guess(&bytes).expect("String must round-trip");
        assert_eq!(
            val,
            serde_json::json!("package(soll-core) & binary(annotations_tests)")
        );
    }

    #[test]
    fn guess_handles_hashmap() {
        let mut m = HashMap::new();
        m.insert("annotations".to_owned(), "ModDeclaration".to_owned());
        let bytes = postcard::to_allocvec(&m).unwrap();
        let val = postcard_to_json_guess(&bytes).expect("HashMap must round-trip");
        assert_eq!(val["annotations"], "ModDeclaration");
    }

    // ── Round-trip schema tests ──────────────────────────────────────
    //
    // Each known annotation key is serialized with its canonical Rust type,
    // then deserialized through `extract_annotations` (key-aware path).
    // This catches postcard ambiguity bugs where one type's bytes are
    // greedily decoded as a different type.

    /// Build an `Annotations` bag with a single entry and extract it.
    fn round_trip(key: &str, annotations: &Annotations) -> serde_json::Value {
        let map = extract_annotations(annotations, &DisplayFilter::All);
        map.get(key)
            .unwrap_or_else(|| panic!("key {key:?} missing from extracted annotations"))
            .clone()
    }

    #[test]
    fn round_trip_gha_job() {
        let mut ann = Annotations::default();
        ann.set(
            &GHA_JOB,
            &GhaJobInfo {
                job_key: "build-cli".to_owned(),
                workflow: ".github/workflows/ci.yml".to_owned(),
                needs: vec!["scope".to_owned()],
            },
        );
        let val = round_trip(GHA_JOB.name, &ann);
        assert_eq!(val["jobKey"], "build-cli");
        assert_eq!(val["needs"], serde_json::json!(["scope"]));
    }

    #[test]
    fn round_trip_gha_all_jobs() {
        let mut ann = Annotations::default();
        ann.set(
            &GHA_ALL_JOBS,
            &vec![
                GhaJobInfo {
                    job_key: "scope".to_owned(),
                    workflow: ".github/workflows/ci.yml".to_owned(),
                    needs: vec![],
                },
                GhaJobInfo {
                    job_key: "build-cli".to_owned(),
                    workflow: ".github/workflows/ci.yml".to_owned(),
                    needs: vec!["scope".to_owned()],
                },
            ],
        );
        let val = round_trip(GHA_ALL_JOBS.name, &ann);
        let arr = val.as_array().expect("gha.all_jobs must be an array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["jobKey"], "scope");
        assert_eq!(arr[1]["jobKey"], "build-cli");
    }

    #[test]
    fn round_trip_gha_needs_graph() {
        let mut graph: HashMap<String, Vec<String>> = HashMap::new();
        graph.insert("scope".to_owned(), vec![]);
        graph.insert("check-crates".to_owned(), vec!["scope".to_owned()]);
        graph.insert("build-napi".to_owned(), vec!["scope".to_owned()]);
        graph.insert(
            "check-packages".to_owned(),
            vec!["scope".to_owned(), "build-napi".to_owned()],
        );
        graph.insert(
            "publish-npm".to_owned(),
            vec![
                "scope".to_owned(),
                "check-crates".to_owned(),
                "build-napi".to_owned(),
                "check-packages".to_owned(),
            ],
        );
        graph.insert(
            "publish-npm-cli".to_owned(),
            vec![
                "scope".to_owned(),
                "check-crates".to_owned(),
                "build-cli".to_owned(),
            ],
        );

        let mut ann = Annotations::default();
        ann.set(&GHA_NEEDS_GRAPH, &graph);
        let val = round_trip(GHA_NEEDS_GRAPH.name, &ann);

        // Must be an object (HashMap), not a GhaJobInfo with garbled fields.
        let obj = val
            .as_object()
            .expect("gha.needs_graph must be a JSON object");
        assert!(
            !obj.contains_key("jobKey"),
            "gha.needs_graph was misdeserialized as GhaJobInfo"
        );
        assert_eq!(
            obj["check-crates"],
            serde_json::json!(["scope"]),
            "needs graph entries must be string arrays"
        );
        assert_eq!(
            obj["publish-npm-cli"],
            serde_json::json!(["scope", "check-crates", "build-cli"]),
        );
    }

    #[test]
    fn round_trip_gha_job_uses() {
        let mut uses: HashMap<String, Vec<String>> = HashMap::new();
        uses.insert(
            "build-cli".to_owned(),
            vec![
                ".github/actions/mise/action.yml".to_owned(),
                ".github/actions/build-cli/action.yml".to_owned(),
            ],
        );

        let mut ann = Annotations::default();
        ann.set(&GHA_JOB_USES, &uses);
        let val = round_trip(GHA_JOB_USES.name, &ann);

        let obj = val.as_object().expect("gha.job_uses must be a JSON object");
        assert_eq!(obj["build-cli"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn round_trip_gha_job_hashes() {
        let mut hashes: HashMap<String, Vec<u8>> = HashMap::new();
        hashes.insert("scope".to_owned(), vec![0xab, 0xcd, 0xef]);
        hashes.insert("build-cli".to_owned(), vec![0x01, 0x23]);

        let mut ann = Annotations::default();
        ann.set(&GHA_JOB_HASHES, &hashes);
        let val = round_trip(GHA_JOB_HASHES.name, &ann);

        let obj = val
            .as_object()
            .expect("gha.job_hashes must be a JSON object");
        // Hashes are hex-encoded strings in JSON output.
        assert_eq!(obj["scope"], "abcdef");
        assert_eq!(obj["build-cli"], "0123");
    }

    #[test]
    fn round_trip_gha_affected_jobs() {
        let jobs = vec![
            "build-napi".to_owned(),
            "check-crates".to_owned(),
            "publish-npm".to_owned(),
        ];

        let mut ann = Annotations::default();
        ann.set(&GHA_AFFECTED_JOBS, &jobs);
        let val = round_trip(GHA_AFFECTED_JOBS.name, &ann);

        assert_eq!(
            val,
            serde_json::json!(["build-napi", "check-crates", "publish-npm"])
        );
    }
}
