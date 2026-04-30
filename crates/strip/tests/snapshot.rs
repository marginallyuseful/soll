//! Walks `tests/snapshot/<category>/<scenario>/` directories and asserts that
//! `strip(before, after, flags)` produces `expected.ts` (or fails with the
//! error code in `error.txt` for the `error/` category).

use std::fs;
use std::path::{Path, PathBuf};

use soll_strip::{strip, Language, StripError, StripOptions};

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Flags {
    strip_comments: bool,
    language: Option<String>,
}

#[test]
fn snapshot_scenarios() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshot");
    let mut failures = Vec::new();
    let mut count = 0;

    for category in read_dirs(&root) {
        for scenario in read_dirs(&category) {
            count += 1;
            if let Err(msg) = run_scenario(&scenario) {
                failures.push(format!("{}: {}", scenario.display(), msg));
            }
        }
    }

    assert!(
        count > 0,
        "expected at least one snapshot scenario at {root:?}"
    );
    if !failures.is_empty() {
        panic!(
            "{} snapshot failures:\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }
}

fn run_scenario(dir: &Path) -> Result<(), String> {
    let before = fs::read(dir.join("before.ts")).map_err(|e| format!("read before: {e}"))?;
    let after = fs::read(dir.join("after.ts")).map_err(|e| format!("read after: {e}"))?;

    let flags: Flags = match fs::read(dir.join("flags.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("flags.json: {e}"))?,
        Err(_) => Flags::default(),
    };
    let opts = StripOptions {
        language: language_from(&flags),
        strip_comments: flags.strip_comments,
    };

    let result = strip(&before, &after, &opts);

    if dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        == Some("error")
    {
        let want = fs::read_to_string(dir.join("error.txt"))
            .map_err(|e| format!("read error.txt: {e}"))?
            .trim()
            .to_string();
        let got = match result {
            Err(StripError::ParseFailed { .. }) => "PARSE_FAILED",
            Err(StripError::InvalidEncoding { .. }) => "INVALID_ENCODING",
            Ok(_) => return Err("expected error, got Ok".into()),
        };
        if got != want {
            return Err(format!("expected error {want}, got {got}"));
        }
        return Ok(());
    }

    let output = result.map_err(|e| format!("strip failed: {e}"))?;
    let expected = fs::read(dir.join("expected.ts")).map_err(|e| format!("read expected: {e}"))?;
    if output.bytes != expected {
        return Err(format!(
            "output mismatch\n--- expected ---\n{}\n--- got ---\n{}",
            String::from_utf8_lossy(&expected),
            String::from_utf8_lossy(&output.bytes),
        ));
    }
    Ok(())
}

fn language_from(flags: &Flags) -> Language {
    match flags.language.as_deref() {
        Some("tsx") => Language::Tsx,
        _ => Language::Typescript,
    }
}

fn read_dirs(p: &Path) -> Vec<PathBuf> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .filter_map(|r| r.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}
