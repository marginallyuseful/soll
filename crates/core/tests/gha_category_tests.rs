//! Tests for GitHub Actions file classification and annotation types.

use soll_core::category::{DataLanguage, FileCategory, Language};
use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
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
