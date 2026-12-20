//! Tag-based annotation extraction from graph nodes with display filtering.
//!
//! Converts the postcard-encoded [`Annotations`] bag on a
//! [`FileNode`](soll_graph::FileNode) into a `HashMap<String, serde_json::Value>`
//! for JSON output, applying display filters to control which keys appear.
//!
//! ## Deterministic deserialization via TypeTag
//!
//! Decoding is delegated to [`soll_annotations_json::decode_annotations`],
//! which reads the leading [`TypeTag`](soll_core::annotations::TypeTag) byte
//! on every entry and dispatches to the exact Rust type. There is no
//! type-guessing fallback — the tag byte fully determines the deserializer,
//! eliminating the class of bugs where compatible postcard wire formats
//! cause silent cross-type misdeserialization.

use std::collections::HashMap;

use soll_core::annotations::Annotations;

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// Decodes every entry via [`soll_annotations_json::decode_annotations`]
/// (which is pure — no filtering), then applies the supplied
/// [`DisplayFilter`] to drop keys the caller does not want surfaced.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    soll_annotations_json::decode_annotations(annotations)
        .into_iter()
        .filter(|(key, _)| should_include_key(key, filter))
        .collect()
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
    use soll_core::GhaJobInfo;

    // ── Round-trip schema tests ──────────────────────────────────────
    //
    // Each known annotation key is serialized with its canonical Rust type,
    // then deserialized through `extract_annotations` (tag-based path).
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
        ann.set_map(&GHA_NEEDS_GRAPH, &graph);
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
        ann.set_map(&GHA_JOB_USES, &uses);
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
        ann.set_map(&GHA_JOB_HASHES, &hashes);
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
