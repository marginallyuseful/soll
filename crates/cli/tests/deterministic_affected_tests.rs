use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const GADGETS_PER_KIND: usize = 12;
const RAYON_THREAD_COUNTS: [&str; 3] = ["1", "2", "8"];
const COLD_RUNS_PER_THREAD_COUNT: usize = 3;
const TRACKED_ONLY: &[&str] = &[];
const WITH_UNTRACKED: &[&str] = &["--include-untracked"];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_files(root: &Path, files: &[(String, String)]) {
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
}

fn committed_repo(files: &[(String, String)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_files(root, files);
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn cold_affected(
    root: &Path,
    rayon_threads: &str,
    discovery_flags: &[&str],
    changed: &[String],
) -> serde_json::Value {
    match std::fs::remove_dir_all(root.join(".git/soll")) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("remove the soll cache: {error}"),
    }
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(discovery_flags)
        .arg("--changed")
        .args(changed)
        .env("RAYON_NUM_THREADS", rayon_threads)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    envelope
        .as_object_mut()
        .expect("the envelope is an object")
        .remove("timing");
    envelope
}

fn cold_runs(root: &Path, discovery_flags: &[&str], changed: &[String]) -> Vec<serde_json::Value> {
    RAYON_THREAD_COUNTS
        .iter()
        .flat_map(|threads| {
            (0..COLD_RUNS_PER_THREAD_COUNT)
                .map(move |_| cold_affected(root, threads, discovery_flags, changed))
        })
        .collect()
}

fn affected_paths(envelope: &serde_json::Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| {
            file["path"]
                .as_str()
                .expect("path must be a string")
                .to_string()
        })
        .collect()
}

fn distinct_path_sets(envelopes: &[serde_json::Value]) -> BTreeSet<BTreeSet<String>> {
    envelopes.iter().map(affected_paths).collect()
}

fn paths(gadget: &str, files: &[&str]) -> BTreeSet<String> {
    (0..GADGETS_PER_KIND)
        .flat_map(|index| {
            files
                .iter()
                .map(move |file| format!("{gadget}{index}/{file}"))
        })
        .collect()
}

fn barrel_fixture(barrels: bool) -> Vec<(String, String)> {
    let mut files = vec![(
        "soll.toml".to_string(),
        format!(
            "[resolve]\nfile-relative = true\ntsconfig-paths = false\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = {barrels}\n"
        ),
    )];
    let gadgets: [(&str, &[(&str, &str)]); 3] = [
        (
            "late",
            &[
                ("a.ts", "export const x = 1;\n"),
                ("b.ts", "export { x } from './a';\n"),
                ("c.ts", "import { x } from './b';\nexport const y = x;\n"),
                ("d.ts", "export const w = 1;\n"),
                (
                    "index.ts",
                    "export { x } from './a';\nexport { y } from './c';\nexport { w } from './d';\n",
                ),
                ("use_x.test.ts", "import { x } from './index';\nconsole.log(x);\n"),
                ("use_y.test.ts", "import { y } from './index';\nconsole.log(y);\n"),
                ("use_w.test.ts", "import { w } from './index';\nconsole.log(w);\n"),
            ],
        ),
        (
            "twopath",
            &[
                ("a.ts", "export const x = 1;\n"),
                ("k.ts", "import { x } from './a';\nexport const k = x;\n"),
                ("n.ts", "import { x } from './a';\nexport const n = x;\n"),
                ("n2.ts", "import { n } from './n';\nexport const z = n;\n"),
                ("e.ts", "export const v = 1;\n"),
                ("b1.ts", "export { k } from './k';\n"),
                (
                    "b2.ts",
                    "export { k } from './b1';\nexport { z } from './n2';\nexport { v } from './e';\n",
                ),
                ("use_k.test.ts", "import { k } from './b2';\nconsole.log(k);\n"),
                ("use_z.test.ts", "import { z } from './b2';\nconsole.log(z);\n"),
                ("use_v.test.ts", "import { v } from './b2';\nconsole.log(v);\n"),
            ],
        ),
        (
            "star",
            &[
                ("a.ts", "export const x = 1;\n"),
                ("m.ts", "import { x } from './a';\nexport const q = x;\n"),
                ("m2.ts", "import { q } from './m';\nexport const q2 = q;\n"),
                ("star.ts", "export * from './m2';\n"),
                (
                    "top.ts",
                    "export { x } from './a';\nexport { q2 } from './star';\n",
                ),
                ("use_q2.test.ts", "import { q2 } from './top';\nconsole.log(q2);\n"),
            ],
        ),
    ];
    for (gadget, sources) in gadgets {
        for index in 0..GADGETS_PER_KIND {
            for (file, content) in sources {
                files.push((format!("{gadget}{index}/{file}"), content.to_string()));
            }
        }
    }
    files
}

fn barrel_repo(barrels: bool) -> TempDir {
    committed_repo(&barrel_fixture(barrels))
}

fn barrel_repo_with_untracked_sources() -> TempDir {
    let files = barrel_fixture(true);
    let (config, sources) = files.split_at(1);
    let repo = committed_repo(config);
    write_files(repo.path(), sources);
    repo
}

fn dependent_barrel_tests() -> BTreeSet<String> {
    let mut tests = paths("late", &["use_x.test.ts", "use_y.test.ts"]);
    tests.extend(paths("twopath", &["use_k.test.ts", "use_z.test.ts"]));
    tests.extend(paths("star", &["use_q2.test.ts"]));
    tests
}

fn changed_barrel_sources() -> Vec<String> {
    ["late", "twopath", "star"]
        .iter()
        .flat_map(|gadget| paths(gadget, &["a.ts"]))
        .collect()
}

fn rust_module_repo() -> TempDir {
    let files: [(&str, &str); 9] = [
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
        ),
        (
            "crates/fixture/Cargo.toml",
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("crates/fixture/src/lib.rs", "pub mod alpha;\npub mod beta;\n"),
        (
            "crates/fixture/src/alpha.rs",
            "mod helpers;\n\npub fn alpha() -> u8 {\n    helpers::value()\n}\n",
        ),
        (
            "crates/fixture/src/beta.rs",
            "mod helpers;\n\npub fn beta() -> u8 {\n    helpers::value()\n}\n",
        ),
        (
            "crates/fixture/src/alpha/helpers.rs",
            "pub fn value() -> u8 {\n    1\n}\n",
        ),
        (
            "crates/fixture/src/beta/helpers.rs",
            "pub fn value() -> u8 {\n    2\n}\n",
        ),
        (
            "crates/fixture/tests/alpha_test.rs",
            "use fixture::alpha::alpha;\n\n#[test]\nfn alpha_returns_one() {\n    assert_eq!(alpha(), 1);\n}\n",
        ),
        (
            "crates/fixture/tests/beta_test.rs",
            "use fixture::beta::beta;\n\n#[test]\nfn beta_returns_two() {\n    assert_eq!(beta(), 2);\n}\n",
        ),
    ];
    let owned: Vec<(String, String)> = files
        .iter()
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect();
    committed_repo(&owned)
}

fn fixture_crate_paths(files: &[&str]) -> BTreeSet<String> {
    files
        .iter()
        .map(|file| format!("crates/fixture/{file}"))
        .collect()
}

#[test]
fn deterministic_affected_output_over_cold_runs_with_barrels() {
    let repo = barrel_repo(true);

    let envelopes = cold_runs(repo.path(), TRACKED_ONLY, &changed_barrel_sources());

    let distinct = distinct_path_sets(&envelopes);
    assert_eq!(
        distinct.len(),
        1,
        "{} distinct affected sets in {} cold runs, sizes {:?}",
        distinct.len(),
        envelopes.len(),
        distinct.iter().map(BTreeSet::len).collect::<Vec<_>>()
    );
    assert!(
        envelopes.iter().all(|envelope| envelope == &envelopes[0]),
        "data or errors differ between cold runs"
    );
    let selected = affected_paths(&envelopes[0]);
    let dependent_tests = dependent_barrel_tests();
    let missed: Vec<&String> = dependent_tests.difference(&selected).collect();
    assert!(
        missed.is_empty(),
        "dependent tests not selected: {missed:?}"
    );
}

#[test]
fn deterministic_affected_output_over_cold_runs_with_untracked_files() {
    let repo = barrel_repo_with_untracked_sources();

    let envelopes = cold_runs(repo.path(), WITH_UNTRACKED, &changed_barrel_sources());

    assert!(
        envelopes.iter().all(|envelope| envelope == &envelopes[0]),
        "data or errors differ between cold runs"
    );
    let selected = affected_paths(&envelopes[0]);
    let dependent_tests = dependent_barrel_tests();
    let missed: Vec<&String> = dependent_tests.difference(&selected).collect();
    assert!(
        missed.is_empty(),
        "dependent tests not selected: {missed:?}"
    );
}

#[test]
fn deterministic_barrel_pruning_removes_only_consumers_of_unaffected_symbols() {
    let with_barrels = barrel_repo(true);
    let without_barrels = barrel_repo(false);
    let changed = changed_barrel_sources();

    let pruned_selection = affected_paths(&cold_affected(
        with_barrels.path(),
        "2",
        TRACKED_ONLY,
        &changed,
    ));
    let full_selection = affected_paths(&cold_affected(
        without_barrels.path(),
        "2",
        TRACKED_ONLY,
        &changed,
    ));

    let mut unaffected_symbol_consumers = paths("late", &["use_w.test.ts"]);
    unaffected_symbol_consumers.extend(paths("twopath", &["use_v.test.ts"]));
    let pruned: BTreeSet<String> = full_selection
        .difference(&pruned_selection)
        .cloned()
        .collect();
    assert!(pruned_selection.is_subset(&full_selection));
    assert_eq!(pruned, unaffected_symbol_consumers);
}

#[test]
fn deterministic_rust_mod_declarations_resolve_per_importing_file() {
    let repo = rust_module_repo();
    let alpha_helpers = vec!["crates/fixture/src/alpha/helpers.rs".to_string()];
    let beta_helpers = vec!["crates/fixture/src/beta/helpers.rs".to_string()];

    let alpha_runs = cold_runs(repo.path(), TRACKED_ONLY, &alpha_helpers);
    let beta_runs = cold_runs(repo.path(), TRACKED_ONLY, &beta_helpers);

    let alpha_dependents = fixture_crate_paths(&[
        "src/alpha/helpers.rs",
        "src/alpha.rs",
        "src/lib.rs",
        "tests/alpha_test.rs",
        "tests/beta_test.rs",
    ]);
    let beta_dependents = fixture_crate_paths(&[
        "src/beta/helpers.rs",
        "src/beta.rs",
        "src/lib.rs",
        "tests/alpha_test.rs",
        "tests/beta_test.rs",
    ]);
    assert_eq!(
        distinct_path_sets(&alpha_runs),
        BTreeSet::from([alpha_dependents])
    );
    assert_eq!(
        distinct_path_sets(&beta_runs),
        BTreeSet::from([beta_dependents])
    );
}
