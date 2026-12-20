//! A manifest of an older cache schema is not reused when `source-versioned = false`.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const PREVIOUS_SCHEMA_VERSION: u32 = 10;
const CHANGED_DATA_FILE: &str = "pkg/schema.json";
const TEST_OF_THE_LOADER: &str = "tests/test_loader.py";

const FILES: [(&str, &str); 6] = [
    (
        "soll.toml",
        "[cache]\nsource-versioned = false\n",
    ),
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("pkg/__init__.py", ""),
    (
        "pkg/loader.py",
        "import json\nfrom pathlib import Path\n\n\ndef schema():\n    return json.loads((Path(__file__).parent / \"schema.json\").read_text())\n",
    ),
    (CHANGED_DATA_FILE, "{\"version\": 1}\n"),
    (
        TEST_OF_THE_LOADER,
        "from pkg.loader import schema\n\n\ndef test_schema():\n    assert schema()[\"version\"] == 1\n",
    ),
];

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn affected_pytest(repository: &Path, changed: &str) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn test_files(envelope: &Value) -> Vec<&str> {
    assert_eq!(envelope["ok"], true, "{envelope}");
    envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .flat_map(|project| project["testFiles"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

fn is_graph_cache_hit(envelope: &Value) -> bool {
    envelope["timing"].get("factsCache").is_none()
}

fn rewrite_manifests_with_schema_version(repository: &Path, schema_version: u32) -> usize {
    let manifests = repository.join(".git").join("soll").join("manifests");
    let commits = soll_store::manifest::list_manifests(&manifests).expect("manifests");
    for commit in &commits {
        let mut manifest =
            soll_store::manifest::read_manifest(&manifests, commit).expect("a manifest");
        manifest.schema_version = schema_version;
        soll_store::manifest::write_manifest(&manifests, commit, &manifest).expect("a manifest");
    }
    commits.len()
}

#[test]
fn a_manifest_of_the_previous_schema_version_is_not_reused_without_source_versioning() {
    let repository = repository();
    affected_pytest(repository.path(), CHANGED_DATA_FILE);
    let warm = affected_pytest(repository.path(), CHANGED_DATA_FILE);
    assert!(
        is_graph_cache_hit(&warm),
        "the control run must hit: {warm}"
    );
    assert_eq!(test_files(&warm), [TEST_OF_THE_LOADER]);

    assert_eq!(
        rewrite_manifests_with_schema_version(repository.path(), PREVIOUS_SCHEMA_VERSION),
        1
    );
    let after_old_cache = affected_pytest(repository.path(), CHANGED_DATA_FILE);

    assert!(
        !is_graph_cache_hit(&after_old_cache),
        "a cache of schema version {PREVIOUS_SCHEMA_VERSION} must not be reused: {after_old_cache}"
    );
    assert_eq!(test_files(&after_old_cache), [TEST_OF_THE_LOADER]);
}
