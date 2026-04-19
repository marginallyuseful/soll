//! Tests for GitHub Actions file classification and annotation types.

use soll_core::annotations::Annotations;
use soll_core::category::{DataLanguage, FileCategory, Language};
use soll_core::gha::{
    GhaJobInfo, GHA_AFFECTED_JOBS_KEY, GHA_ALL_JOBS_KEY, GHA_JOB_HASHES_KEY, GHA_JOB_KEY,
    GHA_JOB_USES_KEY, GHA_NEEDS_GRAPH_KEY,
};
use std::collections::HashMap;
use std::path::Path;

// --- Path-based GHA classification ---

#[test]
fn workflow_yml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/ci.yml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn workflow_yaml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/deploy.yaml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn composite_action_yml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/actions/build-cli/action.yml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn composite_action_yaml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/actions/soll/action.yaml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn non_gha_yml_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new("config/settings.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn non_gha_yaml_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new("pnpm-lock.yaml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn nested_workflow_not_at_root_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new("other/.github/workflows/ci.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn workflow_subdirectory_not_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/sub/ci.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn action_yml_not_in_actions_dir_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/action.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn ts_files_unaffected_by_gha_detection() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/main.ts")),
        FileCategory::Source(Language::TypeScript),
    );
}

// --- Language::GitHubActions predicates ---

#[test]
fn gha_is_not_typescript_family() {
    assert!(!Language::GitHubActions.is_typescript_family());
}

#[test]
fn gha_is_not_rust() {
    assert!(!Language::GitHubActions.is_rust());
}

#[test]
fn gha_is_gha() {
    assert!(Language::GitHubActions.is_gha());
}

// --- GhaJobInfo annotation ---

#[test]
fn gha_job_key_constant() {
    assert_eq!(GHA_JOB_KEY, "gha.job");
}

#[test]
fn gha_job_info_roundtrip_json() {
    let info = GhaJobInfo {
        job_key: "build-cli".to_string(),
        workflow: ".github/workflows/ci.yml".to_string(),
        needs: vec!["scope".to_string()],
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["jobKey"], "build-cli");
    assert_eq!(json["workflow"], ".github/workflows/ci.yml");
    assert_eq!(json["needs"], serde_json::json!(["scope"]));

    let roundtrip: GhaJobInfo = serde_json::from_value(json).unwrap();
    assert_eq!(roundtrip.job_key, "build-cli");
}

#[test]
fn gha_job_hashes_annotation_roundtrips() {
    let mut annotations = Annotations::new();
    let hashes: HashMap<String, Vec<u8>> = HashMap::from([
        ("build".to_owned(), vec![1, 2, 3]),
        ("test".to_owned(), vec![4, 5, 6]),
    ]);
    annotations.set(GHA_JOB_HASHES_KEY, &hashes);
    let got: HashMap<String, Vec<u8>> = annotations.get(GHA_JOB_HASHES_KEY).unwrap();
    assert_eq!(got, hashes);
}

#[test]
fn gha_needs_graph_annotation_roundtrips() {
    let mut annotations = Annotations::new();
    let graph: HashMap<String, Vec<String>> = HashMap::from([
        ("build".to_owned(), vec!["scope".to_owned()]),
        ("scope".to_owned(), vec![]),
    ]);
    annotations.set(GHA_NEEDS_GRAPH_KEY, &graph);
    let got: HashMap<String, Vec<String>> = annotations.get(GHA_NEEDS_GRAPH_KEY).unwrap();
    assert_eq!(got, graph);
}

#[test]
fn gha_job_uses_annotation_roundtrips() {
    let mut annotations = Annotations::new();
    let uses: HashMap<String, Vec<String>> = HashMap::from([(
        "build".to_owned(),
        vec![".github/actions/mise/action.yml".to_owned()],
    )]);
    annotations.set(GHA_JOB_USES_KEY, &uses);
    let got: HashMap<String, Vec<String>> = annotations.get(GHA_JOB_USES_KEY).unwrap();
    assert_eq!(got, uses);
}

#[test]
fn gha_all_jobs_annotation_roundtrips() {
    let mut annotations = Annotations::new();
    let jobs: Vec<GhaJobInfo> = vec![
        GhaJobInfo {
            job_key: "build".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec!["scope".to_owned()],
        },
        GhaJobInfo {
            job_key: "scope".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec![],
        },
    ];
    annotations.set(GHA_ALL_JOBS_KEY, &jobs);
    let got: Vec<GhaJobInfo> = annotations.get(GHA_ALL_JOBS_KEY).unwrap();
    assert_eq!(got, jobs);
}

#[test]
fn gha_affected_jobs_annotation_roundtrips() {
    let mut annotations = Annotations::new();
    let jobs: Vec<String> = vec!["build".to_owned(), "scope".to_owned()];
    annotations.set(GHA_AFFECTED_JOBS_KEY, &jobs);
    let got: Vec<String> = annotations.get(GHA_AFFECTED_JOBS_KEY).unwrap();
    assert_eq!(got, jobs);
}
