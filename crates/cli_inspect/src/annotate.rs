//! Tag-based annotation extraction from graph nodes with display filtering.
//!
//! Converts the postcard-encoded [`Annotations`] bag on a
//! [`FileNode`](soll_graph::FileNode) into a `HashMap<String, serde_json::Value>`
//! for JSON output, applying display filters to control which keys appear.
//!
//! ## Deterministic deserialization via TypeTag
//!
//! Every typed annotation value is prefixed with a 1-byte [`TypeTag`]
//! discriminant. [`extract_annotations`] reads that tag, dispatches to the
//! exact Rust type via [`deserialize_by_tag`], and returns the JSON value.
//! There is no type-guessing fallback — the tag byte fully determines the
//! deserializer, eliminating the class of bugs where compatible postcard wire
//! formats cause silent cross-type misdeserialization.

use std::collections::HashMap;

use soll_core::annotations::{Annotations, TypeTag};
use soll_core::GhaJobInfo;
use soll_core::SymbolFlow;
use soll_facts::custom::bun_config::BunTestConfig;
use soll_facts::custom::kotlin_spring_route::SpringRoute;
use soll_facts::custom::php_exports::PhpDeclaration;
use soll_graph::reducer::builtins::barrel_classifier::BarrelInfo;
use soll_jest_config::types::JestConfig;
use soll_plugin::builtins::generated::collector::GeneratedHeaderAnnotation;
use soll_plugin::builtins::generated::reducer::GeneratedAnnotation;
use soll_resolver::dependency_index::ExternalDependency;
use soll_resolver::kotlin_index::KotlinDeclaration;
use soll_vitest_config::types::{VitestConfig, VitestWorkspace};

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// For each entry, reads the leading [`TypeTag`] byte and dispatches to the
/// correct deserializer via [`deserialize_by_tag`]. Entries whose tag byte
/// is unrecognized or whose deserialization fails are silently skipped.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        let Some((&tag_byte, payload)) = entry.value.split_first() else {
            continue;
        };
        let Some(tag) = TypeTag::from_u8(tag_byte) else {
            continue;
        };
        if let Some(val) = deserialize_by_tag(tag, payload) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Deserializes postcard bytes using the type identified by `tag`.
///
/// Each [`TypeTag`] variant maps to exactly one Rust type. The match is
/// exhaustive, so adding a new variant to `TypeTag` without handling it here
/// will produce a compile error — ensuring new annotation types are never
/// silently dropped.
fn deserialize_by_tag(tag: TypeTag, bytes: &[u8]) -> Option<serde_json::Value> {
    match tag {
        TypeTag::Bool => try_deser::<bool>(bytes),
        TypeTag::U32 => try_deser::<u32>(bytes),
        TypeTag::String => try_deser::<String>(bytes),
        TypeTag::VecString => try_deser::<Vec<String>>(bytes),
        TypeTag::HashMapStringString => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::HashMapStringVecString => try_deser::<HashMap<String, Vec<String>>>(bytes),
        TypeTag::HashMapStringVecU8 => {
            let v: HashMap<String, Vec<u8>> = postcard::from_bytes(bytes).ok()?;
            let hex_map: HashMap<String, String> = v
                .into_iter()
                .map(|(k, raw)| {
                    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
                    (k, hex)
                })
                .collect();
            serde_json::to_value(hex_map).ok()
        }
        TypeTag::GhaJobInfo => try_deser::<GhaJobInfo>(bytes),
        TypeTag::VecGhaJobInfo => try_deser::<Vec<GhaJobInfo>>(bytes),
        TypeTag::SymbolFlow => try_deser::<SymbolFlow>(bytes),
        TypeTag::BarrelInfo => try_deser::<BarrelInfo>(bytes),
        TypeTag::VecPhpDeclaration => try_deser::<Vec<PhpDeclaration>>(bytes),
        TypeTag::ExternalDependency => try_deser::<ExternalDependency>(bytes),
        TypeTag::GeneratedHeader => try_deser::<GeneratedHeaderAnnotation>(bytes),
        TypeTag::Generated => try_deser::<GeneratedAnnotation>(bytes),
        TypeTag::JestConfig => try_deser::<JestConfig>(bytes),
        TypeTag::VitestConfig => try_deser::<VitestConfig>(bytes),
        TypeTag::VitestWorkspace => try_deser::<VitestWorkspace>(bytes),
        TypeTag::VitestAliases => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::BunConfig => try_deser::<BunTestConfig>(bytes),
        TypeTag::VecSpringRoute => try_deser::<Vec<SpringRoute>>(bytes),
        TypeTag::VecKotlinDeclaration => try_deser::<Vec<KotlinDeclaration>>(bytes),
        TypeTag::ContentHash8 => {
            let v: [u8; 8] = postcard::from_bytes(bytes).ok()?;
            let hex: String = v.iter().map(|b| format!("{b:02x}")).collect();
            serde_json::to_value(hex).ok()
        }
    }
}

/// Helper: deserialize postcard bytes as `T` and convert to JSON.
fn try_deser<T: serde::de::DeserializeOwned + serde::Serialize>(
    bytes: &[u8],
) -> Option<serde_json::Value> {
    let v: T = postcard::from_bytes(bytes).ok()?;
    serde_json::to_value(v).ok()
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
