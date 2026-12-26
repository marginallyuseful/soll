use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use soll_store::types::GraphCacheFile;
use tempfile::TempDir;

const LITERAL_KEY: &str = "test_input_literals";
const PATH_ARGUMENT_KEY: &str = "test_path_argument_literals";
const READER_TEST: &str = "packages/p00/test/reads.test.ts";
const MAX_GRAPH_ANNOTATION_BYTES: usize = 1024;
const EDITED_TEST: &str = "packages/p00/test/t0.test.ts";
const EDITED_LITERAL: &str = "../fixtures/data-0.json";
const REPLACEMENT_LITERAL: &str = "../fixtures/extra.json";
const DATA_FIXTURE: &str = "packages/p00/fixtures/data-0.json";
const EXTRA_FIXTURE: &str = "packages/p00/fixtures/extra.json";
const BENCH_CHANGED: &str = "packages/p00/src/f0.ts";
const BENCH_RUNS: usize = 7;

struct Shape {
    packages: usize,
    tests_per_package: usize,
    sources_per_package: usize,
    literals_per_test: usize,
}

const SMALL: Shape = Shape {
    packages: 2,
    tests_per_package: 3,
    sources_per_package: 4,
    literals_per_test: 70,
};

const LARGE: Shape = Shape {
    packages: 50,
    tests_per_package: 60,
    sources_per_package: 200,
    literals_per_test: 70,
};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn mix(seed: u64) -> u64 {
    let mut value = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn test_source(shape: &Shape, package: usize, test: usize) -> String {
    let source = test % shape.sources_per_package;
    let mut text = format!(
        "import {{ expect, it }} from \"vitest\";\nimport {{ value }} from \"../src/f{source}\";\n\nit(\"case {test}\", () => {{\n"
    );
    for literal in 0..shape.literals_per_test {
        if literal % 10 == 0 {
            text.push_str(&format!(
                "  expect(value(\"../fixtures/data-{}.json\")).toBeDefined();\n",
                literal / 10
            ));
        } else {
            let seed = ((package * 100_000 + test) * 1_000 + literal) as u64;
            let (high, low) = (mix(seed), mix(seed ^ 0xA5A5));
            text.push_str(&format!(
                "  expect(value(\"label-{high:016x}-{:08x}\")).toBeDefined();\n",
                low >> 32
            ));
        }
    }
    text.push_str("});\n");
    text
}

fn write_repository(root: &Path, shape: &Shape) {
    write(
        root,
        "package.json",
        "{ \"name\": \"@synth/root\", \"private\": true, \"workspaces\": [\"packages/*\"] }\n",
    );
    for package in 0..shape.packages {
        let base = format!("packages/p{package:02}");
        write(
            root,
            &format!("{base}/package.json"),
            &format!("{{ \"name\": \"@synth/p{package:02}\", \"version\": \"1.0.0\" }}\n"),
        );
        for fixture in 0..=shape.literals_per_test.saturating_sub(1) / 10 {
            write(
                root,
                &format!("{base}/fixtures/data-{fixture}.json"),
                "{ \"synthetic\": true }\n",
            );
        }
        write(
            root,
            &format!("{base}/fixtures/extra.json"),
            "{ \"extra\": true }\n",
        );
        for source in 0..shape.sources_per_package {
            let content = if source == 0 {
                "export const value = (input: string) => input;\n".to_string()
            } else {
                format!(
                    "import {{ value as base }} from \"./f{}\";\nexport const value = (input: string) => base(input);\n",
                    source / 2
                )
            };
            write(root, &format!("{base}/src/f{source}.ts"), &content);
        }
        for test in 0..shape.tests_per_package {
            write(
                root,
                &format!("{base}/test/t{test}.test.ts"),
                &test_source(shape, package, test),
            );
        }
    }
}

fn repository(shape: &Shape) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write_repository(repository.path(), shape);
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

struct Run {
    envelope: serde_json::Value,
    stdout: String,
    stderr: String,
    wall_ms: f64,
}

impl Run {
    fn selected(&self) -> BTreeSet<String> {
        self.envelope["data"]["files"]
            .as_array()
            .unwrap_or_else(|| panic!("the envelope has no files: {}", self.stdout))
            .iter()
            .filter_map(|file| file["path"].as_str())
            .map(str::to_string)
            .collect()
    }

    fn graph_cache_hit(&self) -> bool {
        self.envelope["timing"].get("factsCache").is_none()
    }

    fn digest(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.selected().hash(&mut hasher);
        hasher.finish()
    }

    fn reducer_ms(&self, name: &str) -> u64 {
        self.envelope["timing"]["graphReducers"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["name"] == name)
            .filter_map(|item| item["ms"].as_u64())
            .sum()
    }

    fn graph_reducers_ms(&self) -> f64 {
        self.envelope["timing"]["graphReducers"]["totalMs"]
            .as_u64()
            .unwrap_or_default() as f64
    }

    fn phase(&self, key: &str) -> u64 {
        self.envelope["timing"]["phases"][key]
            .as_u64()
            .unwrap_or_default()
    }
}

fn run_binary(binary: &Path, root: &Path, args: &[&str]) -> Run {
    let start = Instant::now();
    let output = Command::new(binary)
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let envelope = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    Run {
        envelope,
        stdout,
        stderr,
        wall_ms,
    }
}

fn cache_miss_report(first: &Run, second: &Run) -> String {
    format!(
        "overlayFallback of the second run: {}\nfactsCache of the second run: {}\nstderr of the first run:\n{}\nstderr of the second run:\n{}",
        second.envelope["timing"]["overlayFallback"],
        second.envelope["timing"]["factsCache"],
        first.stderr,
        second.stderr
    )
}

fn affected(root: &Path, changed: &str, extra: &[&str]) -> Run {
    let mut args = vec!["affected", "--changed", changed];
    args.extend_from_slice(extra);
    run_binary(Path::new(env!("CARGO_BIN_EXE_soll")), root, &args)
}

fn cached_graph(root: &Path) -> GraphCacheFile {
    let manifests = root.join(".git").join("soll").join("manifests");
    let commits = soll_store::manifest::list_manifests(&manifests).expect("manifests");
    assert_eq!(commits.len(), 1, "one manifest is expected");
    let manifest = soll_store::manifest::read_manifest(&manifests, &commits[0]).expect("manifest");
    let bytes = manifest.graph_bytes.expect("the manifest has a graph");
    postcard::from_bytes(&bytes).expect("the graph decodes")
}

fn warm_repository() -> TempDir {
    let repository = repository(&SMALL);
    let cold = affected(repository.path(), DATA_FIXTURE, &[]);
    assert!(!cold.graph_cache_hit(), "the first run builds the graph");
    let warm = affected(repository.path(), DATA_FIXTURE, &[]);
    assert!(
        warm.graph_cache_hit(),
        "the second run loads the graph\n{}",
        cache_miss_report(&cold, &warm)
    );
    repository
}

#[test]
fn warm_graph_cache_has_no_test_input_literals() {
    let repository = warm_repository();
    let graph = cached_graph(repository.path());
    let test_node = graph
        .nodes
        .iter()
        .find(|node| node.path == EDITED_TEST)
        .expect("the test file is a node");
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| graph.strings[edge.to_idx as usize] == DATA_FIXTURE),
        "the reducer wired the fixture edge, so the control ran: {}",
        test_node.path
    );
    for node in &graph.nodes {
        for annotation in &node.annotations {
            assert_ne!(
                annotation.key, LITERAL_KEY,
                "{} carries {LITERAL_KEY} in the graph cache",
                node.path
            );
            assert!(
                annotation.value.len() <= MAX_GRAPH_ANNOTATION_BYTES,
                "{} carries {} bytes of {} in the graph cache",
                node.path,
                annotation.value.len(),
                annotation.key
            );
        }
    }
}

#[test]
fn warm_graph_cache_has_no_test_path_argument_literals() {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write_repository(root, &SMALL);
    write(
        root,
        READER_TEST,
        "import { readdirSync } from \"node:fs\";\n\nreaddirSync(\"../fixtures\");\n",
    );
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    let cold = affected(root, DATA_FIXTURE, &[]);
    let warm = affected(root, DATA_FIXTURE, &[]);
    assert!(
        warm.graph_cache_hit(),
        "the second run loads the graph\n{}",
        cache_miss_report(&cold, &warm)
    );
    let graph = cached_graph(root);
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| graph.strings[edge.to_idx as usize] == EXTRA_FIXTURE),
        "the reducer wired the directory edge, so the control ran"
    );
    for node in &graph.nodes {
        for annotation in &node.annotations {
            assert_ne!(
                annotation.key, PATH_ARGUMENT_KEY,
                "{} carries {PATH_ARGUMENT_KEY} in the graph cache",
                node.path
            );
        }
    }
}

const DIRECTORY_KEY: &str = "read_inputs.directory_dependencies";
const WIDE_FILES: usize = 20;
const NARROW_FILES: usize = 3;
const LISTING_TEST: &str = "packages/wide/test/lists.test.ts";
const LISTED_DIRECTORY: &str = "packages/wide/test/fixtures";
const LOADER: &str = "packages/wide/src/loader.ts";
const DATA_DIRECTORY: &str = "packages/wide/src/assets/data";
const NARROW_TEST: &str = "packages/wide/test/narrow.test.ts";
const NARROW_DIRECTORY: &str = "packages/wide/test/small";

fn directory_repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write_repository(root, &SMALL);
    write(
        root,
        "packages/wide/package.json",
        "{ \"name\": \"@synth/wide\", \"version\": \"1.0.0\" }\n",
    );
    write(
        root,
        LISTING_TEST,
        "import { readdirSync } from \"node:fs\";\n\nreaddirSync(\"./fixtures\");\n",
    );
    write(
        root,
        NARROW_TEST,
        "import { readdirSync } from \"node:fs\";\n\nreaddirSync(\"./small\");\n",
    );
    write(
        root,
        LOADER,
        "import { readdirSync } from \"node:fs\";\nimport { join } from \"node:path\";\n\nexport const items = readdirSync(join(import.meta.dirname, \"assets\", \"data\"));\n",
    );
    for (directory, files) in [
        (LISTED_DIRECTORY, WIDE_FILES),
        (DATA_DIRECTORY, WIDE_FILES),
        (NARROW_DIRECTORY, NARROW_FILES),
    ] {
        for index in 0..files {
            write(
                root,
                &format!("{directory}/entry-{index:02}.json"),
                "{ \"entry\": true }\n",
            );
        }
    }
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    let cold = affected(root, DATA_FIXTURE, &[]);
    let warm = affected(root, DATA_FIXTURE, &[]);
    assert!(
        warm.graph_cache_hit(),
        "the second run loads the graph\n{}",
        cache_miss_report(&cold, &warm)
    );
    repository
}

fn edges_into(graph: &GraphCacheFile, reader: &str, directory: &str) -> usize {
    let prefix = format!("{directory}/");
    graph
        .edges
        .iter()
        .filter(|edge| graph.strings[edge.from_idx as usize] == reader)
        .filter(|edge| graph.strings[edge.to_idx as usize].starts_with(&prefix))
        .count()
}

fn directory_dependencies(graph: &GraphCacheFile, reader: &str) -> Vec<String> {
    graph
        .nodes
        .iter()
        .find(|node| node.path == reader)
        .and_then(|node| {
            node.annotations
                .iter()
                .find(|annotation| annotation.key == DIRECTORY_KEY)
        })
        .map(|annotation| {
            postcard::from_bytes(&annotation.value[1..]).expect("the annotation decodes")
        })
        .unwrap_or_default()
}

#[test]
fn warm_graph_cache_has_one_directory_dependency_for_a_directory_of_20_files() {
    let repository = directory_repository();
    let graph = cached_graph(repository.path());
    for (reader, directory) in [(LISTING_TEST, LISTED_DIRECTORY), (LOADER, DATA_DIRECTORY)] {
        assert_eq!(
            edges_into(&graph, reader, directory),
            0,
            "{reader} has an edge to a file of {directory}"
        );
        assert_eq!(
            directory_dependencies(&graph, reader),
            [directory],
            "{reader} has one directory dependency"
        );
    }
}

#[test]
fn warm_graph_cache_keeps_the_edges_and_records_the_directory_of_3_files() {
    let repository = directory_repository();
    let graph = cached_graph(repository.path());
    assert_eq!(
        edges_into(&graph, NARROW_TEST, NARROW_DIRECTORY),
        NARROW_FILES
    );
    assert_eq!(
        directory_dependencies(&graph, NARROW_TEST),
        [NARROW_DIRECTORY]
    );
}

#[test]
fn warm_graph_cache_edge_count_of_the_directories_fixture() {
    let repository = directory_repository();
    assert_eq!(cached_graph(repository.path()).edges.len(), 57);
}

#[test]
fn default_output_has_no_test_input_literals() {
    let repository = warm_repository();
    let root = repository.path();
    for extra in [&[][..], &["--no-cache"][..]] {
        let run = affected(root, DATA_FIXTURE, extra);
        assert!(
            !run.stdout.contains(LITERAL_KEY),
            "the output of `affected {extra:?}` carries {LITERAL_KEY}"
        );
    }
}

#[test]
fn selection_is_equal_for_cold_warm_and_uncached_runs() {
    let repository = repository(&SMALL);
    let root = repository.path();
    let cold = affected(root, DATA_FIXTURE, &[]);
    let warm = affected(root, DATA_FIXTURE, &[]);
    let uncached = affected(root, DATA_FIXTURE, &["--no-cache"]);
    assert!(
        warm.graph_cache_hit(),
        "the warm run loads the graph\n{}",
        cache_miss_report(&cold, &warm)
    );
    assert!(
        cold.selected().contains(EDITED_TEST),
        "the fixture selects its test: {:?}",
        cold.selected()
    );
    assert_eq!(cold.selected(), warm.selected());
    assert_eq!(cold.selected(), uncached.selected());
}

#[test]
fn edit_of_a_test_file_moves_its_selection_in_every_cache_state() {
    let repository = warm_repository();
    let root = repository.path();
    let before = affected(root, EXTRA_FIXTURE, &[]);
    assert!(!before.selected().contains(EDITED_TEST));

    let source = std::fs::read_to_string(root.join(EDITED_TEST)).expect("the test file");
    assert!(source.contains(EDITED_LITERAL));
    write(
        root,
        EDITED_TEST,
        &source.replace(EDITED_LITERAL, REPLACEMENT_LITERAL),
    );

    let states = ["dirty", "committed", "warm after the commit"];
    for state in states {
        if state == "committed" {
            git(root, &["add", "--all"]);
            git(root, &["commit", "--quiet", "-m", "edit"]);
        }
        let extra = affected(root, EXTRA_FIXTURE, &[]);
        let extra_uncached = affected(root, EXTRA_FIXTURE, &["--no-cache"]);
        assert!(
            extra.selected().contains(EDITED_TEST),
            "{state}: {EXTRA_FIXTURE} selects the edited test: {:?}",
            extra.selected()
        );
        assert_eq!(extra.selected(), extra_uncached.selected(), "{state}");
        let data = affected(root, DATA_FIXTURE, &[]);
        let data_uncached = affected(root, DATA_FIXTURE, &["--no-cache"]);
        assert!(
            !data.selected().contains(EDITED_TEST),
            "{state}: {DATA_FIXTURE} no longer selects the edited test"
        );
        assert_eq!(data.selected(), data_uncached.selected(), "{state}");
    }
}

fn overlay_fallback(run: &Run) -> Option<String> {
    let value = run.envelope["timing"]
        .get("overlayFallback")
        .unwrap_or_else(|| panic!("the timing has no overlayFallback: {}", run.stdout));
    value.as_str().map(str::to_string)
}

#[test]
fn uncommitted_edit_of_a_test_literal_selects_the_test_in_the_overlay_run_as_in_the_uncached_run() {
    let repository = warm_repository();
    let root = repository.path();
    let source = std::fs::read_to_string(root.join(EDITED_TEST)).expect("the test file");
    write(
        root,
        EDITED_TEST,
        &source.replace(EDITED_LITERAL, REPLACEMENT_LITERAL),
    );

    let overlay = affected(root, EXTRA_FIXTURE, &["--changed", EDITED_TEST]);
    let uncached = affected(
        root,
        EXTRA_FIXTURE,
        &["--changed", EDITED_TEST, "--no-cache"],
    );
    assert_eq!(
        overlay_fallback(&overlay),
        None,
        "the warm run takes the overlay path"
    );
    assert!(
        overlay.selected().contains(EDITED_TEST),
        "{EXTRA_FIXTURE} selects the edited test: {:?}",
        overlay.selected()
    );
    assert_eq!(overlay.selected(), uncached.selected());

    let outside = affected(root, EXTRA_FIXTURE, &[]);
    assert_eq!(
        overlay_fallback(&outside).as_deref(),
        Some("dirty-outside-changed"),
        "the edited test is outside --changed, so the run rebuilds"
    );
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn copy_repository(from: &Path, to: &Path) {
    let status = Command::new("cp")
        .args(["-a"])
        .arg(from)
        .arg(to)
        .status()
        .expect("cp runs");
    assert!(status.success(), "cp -a failed");
}

fn binaries() -> Vec<(String, PathBuf)> {
    match std::env::var("SOLL_BENCH_BINS") {
        Ok(list) => list
            .split(',')
            .filter_map(|entry| entry.split_once('='))
            .map(|(label, path)| (label.to_string(), PathBuf::from(path)))
            .collect(),
        Err(_) => vec![(
            "head".to_string(),
            PathBuf::from(env!("CARGO_BIN_EXE_soll")),
        )],
    }
}

fn median_of(runs: &[Run], value: impl Fn(&Run) -> f64) -> f64 {
    median(runs.iter().map(value).collect())
}

fn report(label: &str, state: &str, runs: &[Run]) {
    let phase = |key: &str| median_of(runs, |run| run.phase(key) as f64) as u64;
    println!(
        "BENCH {label} {state} selected={} bytes={} processWallMs={:.1} wallUs={} graphCacheUs={} manifestLoadUs={} outputUs={} factsUs={} reducersUs={} readInputsMs={} graphReducersMs={}",
        runs[0].selected().len(),
        runs[0].stdout.len(),
        median_of(runs, |run| run.wall_ms),
        phase("wallUs"),
        phase("graphCacheUs"),
        phase("manifestLoadUs"),
        phase("outputUs"),
        phase("factsUs"),
        phase("reducersUs"),
        median_of(runs, |run| run.reducer_ms("ReadInputs") as f64) as u64,
        median_of(runs, Run::graph_reducers_ms) as u64,
    );
}

fn report_selection(label: &str, state: &str, run: &Run) {
    println!(
        "SELECT {label} {state} changed={DATA_FIXTURE} selected={} digest={:016x}",
        run.selected().len(),
        run.digest()
    );
}

#[test]
#[ignore = "benchmark: set SOLL_BENCH_BINS=label=path,label=path and run with --nocapture"]
fn warm_affected_wall_time_of_the_synthetic_repository() {
    let origin = repository(&LARGE);
    let copies = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (label, binary) in binaries() {
        let root = copies.path().join(&label);
        copy_repository(origin.path(), &root);
        let args = ["affected", "--changed", BENCH_CHANGED];
        let data_args = ["affected", "--changed", DATA_FIXTURE];
        let cold = run_binary(&binary, &root, &data_args);
        assert!(!cold.graph_cache_hit(), "{label}: the cache run builds");
        report_selection(&label, "cold", &cold);
        report_selection(&label, "warm", &run_binary(&binary, &root, &data_args));
        let warm: Vec<Run> = (0..BENCH_RUNS)
            .map(|_| run_binary(&binary, &root, &args))
            .collect();
        assert!(
            warm.iter().all(Run::graph_cache_hit),
            "{label}: warm runs hit"
        );
        report(&label, "warm", &warm);

        let source = std::fs::read_to_string(root.join(BENCH_CHANGED)).expect("a source file");
        write(
            &root,
            BENCH_CHANGED,
            &format!("{source}export const edited = 1;\n"),
        );
        let dirty: Vec<Run> = (0..BENCH_RUNS)
            .map(|_| run_binary(&binary, &root, &args))
            .collect();
        report(&label, "dirty", &dirty);
        report_selection(&label, "dirty", &run_binary(&binary, &root, &data_args));
    }
}
