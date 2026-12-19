use std::path::Path;
use std::process::Command;

use soll_cli::output::{PhaseTiming, Timing};
use tempfile::TempDir;

const PHASE_KEYS: &[&str] = &[
    "startupUs",
    "argParseUs",
    "configLoadUs",
    "gitCacheOpenUs",
    "packVfsUs",
    "buildSetupUs",
    "buildExitUs",
    "discoveryUs",
    "fileSetUs",
    "manifestLoadUs",
    "topologyUs",
    "cacheValidatorUs",
    "extensionIndexUs",
    "headRevUs",
    "graphCacheUs",
    "workingTreeUs",
    "indexSizesUs",
    "resolutionCacheUs",
    "internerSeedUs",
    "factsUs",
    "baseGraphUs",
    "preResolvedUs",
    "reducersUs",
    "assemblyUs",
    "pipelineOtherUs",
    "blobFlushUs",
    "treeCleanUs",
    "oidSnapshotUs",
    "manifestEncodeUs",
    "manifestWriteUs",
    "pruneUs",
    "changedFilesUs",
    "deoptsUs",
    "affectedUs",
    "outputUs",
    "wallUs",
    "accountedUs",
    "unaccountedUs",
];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.ts"), "export const a = 1;\n").unwrap();
    std::fs::write(
        root.join("src/b.ts"),
        "import { a } from './a';\nexport const b = a;\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn run_affected(root: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", "src/a.ts"])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    serde_json::from_slice(&output.stdout).expect("stdout must be JSON")
}

#[test]
fn phase_timing_serializes_all_phase_keys() {
    let value = serde_json::to_value(Timing::default()).unwrap();
    let phases = &value["phases"];
    for key in PHASE_KEYS {
        assert!(phases.get(key).is_some(), "phases.{key} missing");
    }
}

#[test]
fn phase_timing_seal_sets_accounted_and_unaccounted() {
    let mut phases = PhaseTiming {
        startup_us: 10,
        config_load_us: 20,
        output_us: 5,
        ..PhaseTiming::default()
    };
    phases.seal(100);
    assert_eq!(phases.wall_us, 100);
    assert_eq!(phases.accounted_us, 35);
    assert_eq!(phases.unaccounted_us, 65);
}

#[test]
fn phase_timing_seal_saturates_when_phases_exceed_wall() {
    let mut phases = PhaseTiming {
        startup_us: 90,
        ..PhaseTiming::default()
    };
    phases.seal(50);
    assert_eq!(phases.unaccounted_us, 0);
}

#[test]
fn phase_timing_affected_reports_phases_within_wall() {
    let dir = init_repo();
    let envelope = run_affected(dir.path());
    let phases = &envelope["timing"]["phases"];
    for key in PHASE_KEYS {
        assert!(phases.get(key).is_some(), "phases.{key} missing");
    }
    let wall = phases["wallUs"].as_u64().unwrap();
    let accounted = phases["accountedUs"].as_u64().unwrap();
    assert!(wall > 0, "wallUs must be measured");
    assert!(accounted > 0, "accountedUs must be measured");
    assert!(accounted <= wall, "phases overlap: {accounted} > {wall}");
    assert!(phases["discoveryUs"].as_u64().unwrap() > 0);
    assert!(phases["outputUs"].as_u64().unwrap() > 0);
}
