//! `soll check ts-cycles` on synthetic TypeScript repositories.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use soll_cli::graph_builder::build_graph_for_diagnose;
use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_graph::cycles::detect_cycles;
use soll_plugin::registry::PluginRegistry;
use tempfile::TempDir;

const BASELINE_FILE: &str = "ts-cycles.baseline.json";

const VALUE_A: (&str, &str) = (
    "cycles/value/a.ts",
    "import { b } from './b';\nexport const a = () => b;\n",
);
const VALUE_B: (&str, &str) = (
    "cycles/value/b.ts",
    "import { a } from './a';\nexport const b = () => a;\n",
);
const TYPE_ONLY_A: (&str, &str) = (
    "cycles/type-only/a.ts",
    "import type { B } from './b';\nexport interface A {\n  b: B;\n}\n",
);
const TYPE_ONLY_B: (&str, &str) = (
    "cycles/type-only/b.ts",
    "import type { A } from './a';\nexport interface B {\n  a: A;\n}\n",
);
const RE_EXPORT_A: (&str, &str) = (
    "cycles/re-export/a.ts",
    "export * from './b';\nexport const a = 1;\n",
);
const RE_EXPORT_B: (&str, &str) = (
    "cycles/re-export/b.ts",
    "export { a } from './a';\nexport const b = 2;\n",
);
const DYNAMIC_A: (&str, &str) = (
    "cycles/dynamic/a.ts",
    "export const load = () => import('./b');\n",
);
const DYNAMIC_B: (&str, &str) = (
    "cycles/dynamic/b.ts",
    "import { load } from './a';\nexport const b = load;\n",
);
const PLANTED_CYCLES: [(&str, &str); 8] = [
    VALUE_A,
    VALUE_B,
    TYPE_ONLY_A,
    TYPE_ONLY_B,
    RE_EXPORT_A,
    RE_EXPORT_B,
    DYNAMIC_A,
    DYNAMIC_B,
];

const VALUE_CYCLE: [&str; 2] = ["cycles/value/a.ts", "cycles/value/b.ts"];
const TYPE_ONLY_CYCLE: [&str; 2] = ["cycles/type-only/a.ts", "cycles/type-only/b.ts"];
const RE_EXPORT_CYCLE: [&str; 2] = ["cycles/re-export/a.ts", "cycles/re-export/b.ts"];
const DYNAMIC_CYCLE: [&str; 2] = ["cycles/dynamic/a.ts", "cycles/dynamic/b.ts"];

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

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        let target = repository.path().join(path);
        std::fs::create_dir_all(target.parent().expect("a parent")).expect("a directory");
        std::fs::write(target, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn repository_with_baseline(files: &[(&str, &str)], baseline: &str) -> TempDir {
    let mut all_files = files.to_vec();
    all_files.push((BASELINE_FILE, baseline));
    repository_with(&all_files)
}

fn repository_with_scope(files: &[(&str, &str)], paths: &[&str]) -> TempDir {
    let globs = json!(paths).to_string();
    let config = format!("[plugins.ts-cycles]\npaths = {globs}\n");
    let mut all_files = files.to_vec();
    all_files.push(("soll.toml", &config));
    repository_with(&all_files)
}

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn data(&self, field: &str) -> &Value {
        &self.envelope["data"][field]
    }
}

fn soll(repository: &Path, args: &[&str]) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    SollRun {
        exit_code: output.status.code(),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn cycle_check(repository: &Path) -> SollRun {
    soll(repository, &["check", "ts-cycles"])
}

fn strict_cycle_check(repository: &Path) -> SollRun {
    soll(repository, &["check", "ts-cycles", "--strict"])
}

#[test]
fn value_type_only_and_re_export_cycles_are_reported() {
    let repository = repository_with(&PLANTED_CYCLES);

    let run = cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(
        run.data("cycles"),
        &json!([RE_EXPORT_CYCLE, TYPE_ONLY_CYCLE, VALUE_CYCLE])
    );
}

#[test]
fn dynamic_import_cycle_is_not_reported() {
    let repository = repository_with(&PLANTED_CYCLES);

    let run = cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    let reported = run.data("cycles").to_string();
    assert!(!reported.contains("cycles/dynamic"), "{reported}");
}

#[test]
fn raw_cycle_detection_finds_the_dynamic_cycle() {
    let repository = repository_with(&PLANTED_CYCLES);
    let registry = PluginRegistry::new().with_defaults();
    let build = build_graph_for_diagnose(
        repository.path(),
        &OsFs,
        &registry,
        SollConfig::all_provisions(),
    )
    .expect("a graph");
    let graph = &build.result.graph;

    let raw: BTreeSet<BTreeSet<String>> = detect_cycles(graph)
        .iter()
        .map(|cycle| {
            cycle
                .path
                .iter()
                .filter_map(|file| graph.node(*file))
                .map(|node| node.path.as_str().to_owned())
                .collect()
        })
        .collect();

    let expected: BTreeSet<BTreeSet<String>> =
        [DYNAMIC_CYCLE, RE_EXPORT_CYCLE, TYPE_ONLY_CYCLE, VALUE_CYCLE]
            .iter()
            .map(|cycle| cycle.iter().map(|file| file.to_string()).collect())
            .collect();
    assert_eq!(raw, expected);
}

#[test]
fn dynamic_import_cycle_alone_passes_strict() {
    let repository = repository_with(&[DYNAMIC_A, DYNAMIC_B]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn script_files_of_every_extension_close_a_cycle() {
    let repository = repository_with(&[
        ("m/a.mts", "import './b.mjs';\n"),
        ("m/b.mts", "import './a.mjs';\n"),
        ("c/a.cts", "import './b.cjs';\n"),
        ("c/b.cts", "import './a.cjs';\n"),
        ("x/a.tsx", "import './b';\n"),
        ("x/b.jsx", "import './a';\n"),
        ("j/a.js", "import './b.js';\n"),
        ("j/b.js", "import './a.js';\n"),
    ]);

    let run = cycle_check(repository.path());

    assert_eq!(
        run.data("cycles"),
        &json!([
            ["c/a.cts", "c/b.cts"],
            ["j/a.js", "j/b.js"],
            ["m/a.mts", "m/b.mts"],
            ["x/a.tsx", "x/b.jsx"]
        ])
    );
}

#[test]
fn cycle_outside_the_scope_is_not_reported() {
    let repository = repository_with_scope(&PLANTED_CYCLES, &["cycles/value/**"]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([VALUE_CYCLE]));
    assert_eq!(
        run.data("stale"),
        &json!([{ "cycle": VALUE_CYCLE, "newFiles": VALUE_CYCLE }])
    );
}

#[test]
fn cycles_outside_every_scope_path_pass_strict() {
    let repository = repository_with_scope(&PLANTED_CYCLES, &["packages/**"]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn scope_takes_several_globs() {
    let repository = repository_with_scope(
        &PLANTED_CYCLES,
        &["cycles/value/*.ts", "cycles/type-only/**"],
    );

    let run = cycle_check(repository.path());

    assert_eq!(run.data("cycles"), &json!([TYPE_ONLY_CYCLE, VALUE_CYCLE]));
}

#[test]
fn cycle_through_a_file_outside_the_scope_is_not_reported() {
    let repository = repository_with_scope(
        &[
            ("inside/a.ts", "import '../outside/c';\n"),
            ("outside/c.ts", "import '../inside/a';\n"),
        ],
        &["inside/**"],
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn cycle_inside_the_scope_is_reported_when_another_cycle_joins_it_from_outside() {
    let repository = repository_with_scope(
        &[
            ("inside/a.ts", "import './b';\n"),
            ("inside/b.ts", "import './a';\nimport '../outside/c';\n"),
            ("outside/c.ts", "import '../inside/b';\n"),
        ],
        &["inside/**"],
    );

    let run = cycle_check(repository.path());

    assert_eq!(run.data("cycles"), &json!([["inside/a.ts", "inside/b.ts"]]));
}

#[test]
fn baselined_cycle_is_not_reported_as_stale() {
    let repository =
        repository_with_baseline(&[VALUE_A, VALUE_B], &json!([VALUE_CYCLE]).to_string());

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([VALUE_CYCLE]));
    assert_eq!(run.data("stale"), &json!([]));
    assert_eq!(run.data("removable"), &json!([]));
}

#[test]
fn fixed_baseline_cycle_is_removable() {
    let repository = repository_with_baseline(
        &[
            VALUE_A,
            ("cycles/value/b.ts", "export const b = () => 1;\n"),
        ],
        &json!([VALUE_CYCLE]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
    assert_eq!(run.data("stale"), &json!([]));
    assert_eq!(run.data("removable"), &json!([VALUE_CYCLE]));
}

#[test]
fn cycle_that_the_baseline_does_not_list_is_stale() {
    let repository = repository_with_baseline(
        &[VALUE_A, VALUE_B, TYPE_ONLY_A, TYPE_ONLY_B],
        &json!([VALUE_CYCLE]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(
        run.data("stale"),
        &json!([{ "cycle": TYPE_ONLY_CYCLE, "newFiles": TYPE_ONLY_CYCLE }])
    );
}

#[test]
fn python_baseline_file_is_not_read() {
    let repository = repository_with(&[
        VALUE_A,
        VALUE_B,
        (
            "python-cycles.baseline.json",
            &json!([VALUE_CYCLE]).to_string(),
        ),
    ]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.data("stale")[0]["cycle"], json!(VALUE_CYCLE));
}

#[test]
fn stale_cycle_exits_zero_without_strict() {
    let repository = repository_with(&[VALUE_A, VALUE_B]);

    let run = cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("stale")[0]["cycle"], json!(VALUE_CYCLE));
}

#[test]
fn repository_without_a_cycle_passes_strict() {
    let repository = repository_with(&[VALUE_A, ("cycles/value/b.ts", "export const b = 1;\n")]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn invalid_scope_glob_fails_with_a_message() {
    let repository = repository_with_scope(&[VALUE_A, VALUE_B], &["cycles/[value"]);

    let run = cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.envelope["errors"][0]["code"], json!("INVALID_CONFIG"));
    let message = run.envelope["errors"][0]["message"].as_str().unwrap_or("");
    assert!(message.contains("[plugins.ts-cycles]"), "{message}");
}

fn assert_baseline_error(run: &SollRun) {
    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.envelope["ok"], json!(false), "{}", run.envelope);
    assert_eq!(run.envelope["errors"][0]["code"], json!("INVALID_CONFIG"));
    let message = run.envelope["errors"][0]["message"].as_str().unwrap_or("");
    assert!(message.contains(BASELINE_FILE), "{message}");
}

#[test]
fn baseline_with_a_trailing_comma_fails_with_a_message() {
    let repository = repository_with_baseline(
        &[VALUE_A, VALUE_B],
        "[[\"cycles/value/a.ts\", \"cycles/value/b.ts\"],]",
    );

    assert_baseline_error(&cycle_check(repository.path()));
}

#[test]
fn baseline_with_a_merge_conflict_marker_fails_with_a_message() {
    let baseline = format!(
        "<<<<<<< HEAD\n{}\n=======\n[]\n>>>>>>> branch\n",
        json!([VALUE_CYCLE])
    );
    let repository = repository_with_baseline(&[VALUE_A, VALUE_B], &baseline);

    assert_baseline_error(&strict_cycle_check(repository.path()));
}

#[test]
fn baseline_of_the_wrong_shape_fails_with_a_message() {
    let repository = repository_with_baseline(&[VALUE_A, VALUE_B], "{\"cycles\": []}");

    assert_baseline_error(&cycle_check(repository.path()));
}

#[test]
fn baseline_that_cannot_be_read_fails_with_a_message() {
    let repository = repository_with(&[VALUE_A, VALUE_B]);
    std::fs::create_dir(repository.path().join(BASELINE_FILE)).expect("a directory");

    assert_baseline_error(&cycle_check(repository.path()));
}

#[test]
fn missing_baseline_is_an_empty_baseline() {
    let repository = repository_with(&[VALUE_A, VALUE_B]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.envelope["ok"], json!(true), "{}", run.envelope);
    assert_eq!(run.data("stale")[0]["cycle"], json!(VALUE_CYCLE));
}
