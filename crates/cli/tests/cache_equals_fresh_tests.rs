use std::path::Path;
use std::process::Command;

use soll_core::annotations::TypeTag;
use soll_store::plugin_store::{
    write_snapshot, PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};
use soll_store::types::CachedAnnotation;
use tempfile::TempDir;

const SEEDS: [u64; 12] = [1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233];
const PLUGIN_OP: usize = 5;
const OP_WEIGHTS: [usize; 9] = [1, 1, 3, 3, 1, 6, 1, 1, 1];
const STEPS: usize = 12;
const SOURCE_FILES: usize = 6;
const CHUNK: &str = ".soll/chunks/main.js";

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x >> 11
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self) -> bool {
        self.next().is_multiple_of(2)
    }
}

#[derive(Clone, Copy)]
struct Toggles {
    tsconfig_paths: bool,
    barrels: bool,
    alias_to_lib: bool,
    workspaces: bool,
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn soll_toml(t: Toggles) -> String {
    format!(
        "[resolve]\nfile-relative = true\ntsconfig-paths = {}\nworkspaces = {}\npackage-manager = false\n\n[analysis]\nbarrels = {}\nbundler = true\nbrowser-test = true\n",
        t.tsconfig_paths, t.workspaces, t.barrels
    )
}

fn tsconfig(t: Toggles) -> String {
    let target = if t.alias_to_lib { "lib" } else { "src" };
    format!(
        "{{ \"compilerOptions\": {{ \"baseUrl\": \".\", \"paths\": {{ \"@/*\": [\"{target}/*\"] }} }} }}\n"
    )
}

fn package_json(t: Toggles) -> String {
    let workspaces = if t.workspaces {
        "[\"packages/*\"]"
    } else {
        "[]"
    };
    format!("{{ \"name\": \"fixture\", \"private\": true, \"workspaces\": {workspaces} }}\n")
}

fn source(index: usize, import: Option<usize>) -> String {
    let mut text = String::new();
    if let Some(target) = import {
        text.push_str(&format!("import {{ v{target} }} from './f{target}';\n"));
    }
    if index == SOURCE_FILES - 1 {
        text.push_str("import { p1 } from '@fx/p1';\nimport { g0 } from '@/g0';\n");
    }
    text.push_str(&format!("export const v{index} = {index};\n"));
    text
}

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let toggles = Toggles {
        tsconfig_paths: true,
        barrels: false,
        alias_to_lib: false,
        workspaces: true,
    };
    write(root, "soll.toml", &soll_toml(toggles));
    write(root, "tsconfig.json", &tsconfig(toggles));
    write(root, "package.json", &package_json(toggles));
    for i in 0..SOURCE_FILES {
        write(root, &format!("src/f{i}.ts"), &source(i, i.checked_sub(1)));
    }
    write(root, "src/g0.ts", "export const g0 = 0;\n");
    write(root, "lib/g0.ts", "export const g0 = 1;\n");
    write(
        root,
        "packages/p1/package.json",
        "{ \"name\": \"@fx/p1\", \"main\": \"index.ts\" }\n",
    );
    write(root, "packages/p1/index.ts", "export const p1 = 1;\n");
    write(root, "e2e/one.spec.ts", "export const one = 1;\n");
    write(root, "e2e/two.spec.ts", "export const two = 2;\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    dir
}

fn run_soll(root: &Path, changed: &str, no_cache: bool) -> Vec<serde_json::Value> {
    let mut args = vec!["affected", "--changed", changed];
    if no_cache {
        args.push("--no-cache");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(&args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut files: Vec<serde_json::Value> = value["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("files must be an array: {value}"))
        .clone();
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    files
}

fn chunk_snapshot(edges: &[(String, String)], with_node: bool) -> PluginSnapshot {
    let payload = postcard::to_allocvec("chunk").expect("encode annotation");
    let mut value = vec![TypeTag::String as u8];
    value.extend_from_slice(&payload);
    let nodes = if with_node {
        vec![PluginNode {
            path: CHUNK.to_owned(),
            annotations: vec![CachedAnnotation {
                key: "type".to_owned(),
                value,
            }],
        }]
    } else {
        Vec::new()
    };
    PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes,
        edges: edges
            .iter()
            .map(|(from, to)| PluginEdge {
                from: from.clone(),
                to: to.clone(),
            })
            .collect(),
    }
}

struct Fixture {
    dir: TempDir,
    rng: Rng,
    toggles: Toggles,
    commits: usize,
    new_files: usize,
}

impl Fixture {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn commit_all(&mut self, message: &str) {
        git(self.root(), &["add", "-A"]);
        git(self.root(), &["commit", "--allow-empty", "-m", message]);
        self.commits += 1;
    }

    fn settle(&mut self, message: &str) {
        match self.rng.below(4) {
            0 => {}
            1 => {
                git(self.root(), &["add", "-A"]);
            }
            _ => self.commit_all(message),
        }
    }

    fn rewrite_source(&mut self) {
        let index = self.rng.below(SOURCE_FILES);
        let import = if index == 0 {
            None
        } else {
            Some(self.rng.below(index))
        };
        let mut text = source(index, import);
        text.push_str(&format!("// edit {}\n", self.rng.next() % 1000));
        write(self.root(), &format!("src/f{index}.ts"), &text);
    }

    fn apply(&mut self, op: usize) -> &'static str {
        match op {
            0 => {
                self.rewrite_source();
                "source edit, unstaged"
            }
            1 => {
                self.rewrite_source();
                git(self.root(), &["add", "-A"]);
                "source edit, staged"
            }
            2 => {
                self.rewrite_source();
                self.commit_all("edit");
                "source edit, committed"
            }
            3 => {
                self.new_files += 1;
                let target = self.rng.below(SOURCE_FILES);
                let name = format!("src/n{}.ts", self.new_files);
                write(
                    self.root(),
                    &name,
                    &format!(
                        "import {{ v{target} }} from './f{target}';\nexport const n = v{target};\n"
                    ),
                );
                self.commit_all("new file");
                "new commit"
            }
            4 => {
                if self.commits > 1 {
                    git(self.root(), &["reset", "--soft", "HEAD~1"]);
                    self.commits -= 1;
                    "git reset --soft"
                } else {
                    self.new_files += 1;
                    write(
                        self.root(),
                        &format!("src/n{}.ts", self.new_files),
                        "export const n = 0;\n",
                    );
                    self.commit_all("new file");
                    "new commit (reset skipped)"
                }
            }
            5 => {
                let targets = ["src/f0.ts", "src/f2.ts", "src/g0.ts"];
                let mut edges: Vec<(String, String)> = Vec::new();
                for target in targets {
                    if self.rng.chance() {
                        edges.push((CHUNK.to_owned(), target.to_owned()));
                    }
                }
                let spec = if self.rng.chance() { "one" } else { "two" };
                let bundler = chunk_snapshot(&edges, true);
                let browser =
                    chunk_snapshot(&[(format!("e2e/{spec}.spec.ts"), CHUNK.to_owned())], false);
                write_snapshot(self.root(), "bundler", &bundler).expect("bundler snapshot");
                write_snapshot(self.root(), "browser-test", &browser)
                    .expect("browser-test snapshot");
                "plugin snapshot at the same HEAD"
            }
            6 => {
                if self.rng.chance() {
                    self.toggles.tsconfig_paths = !self.toggles.tsconfig_paths;
                } else {
                    self.toggles.barrels = !self.toggles.barrels;
                }
                write(self.root(), "soll.toml", &soll_toml(self.toggles));
                self.settle("soll.toml");
                "soll.toml edit"
            }
            7 => {
                self.toggles.alias_to_lib = !self.toggles.alias_to_lib;
                write(self.root(), "tsconfig.json", &tsconfig(self.toggles));
                self.settle("tsconfig.json");
                "tsconfig.json edit"
            }
            _ => {
                self.toggles.workspaces = !self.toggles.workspaces;
                write(self.root(), "package.json", &package_json(self.toggles));
                self.settle("package.json");
                "package.json edit"
            }
        }
    }
}

const QUERIES: [&str; 5] = [
    "src/f0.ts",
    "src/f2.ts",
    "lib/g0.ts",
    "packages/p1/index.ts",
    "src/g0.ts",
];

fn fresh_copy(root: &Path) -> TempDir {
    let copy = TempDir::new().expect("temp dir");
    let status = Command::new("cp")
        .arg("-a")
        .arg(format!("{}/.", root.display()))
        .arg(copy.path())
        .status()
        .expect("spawn cp");
    assert!(status.success(), "cp -a failed");
    let soll_dir = copy.path().join(".git/soll");
    if let Ok(entries) = std::fs::read_dir(&soll_dir) {
        for entry in entries.flatten() {
            if entry.file_name() == "plugins" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path).expect("remove cache directory");
            } else {
                std::fs::remove_file(&path).expect("remove cache file");
            }
        }
    }
    copy
}

fn paths(files: &[serde_json::Value]) -> Vec<&str> {
    files.iter().filter_map(|f| f["path"].as_str()).collect()
}

fn check(fixture: &Fixture, seed: u64, step: usize, history: &[&str], query: &str) {
    let warm = run_soll(fixture.root(), query, false);
    let copy = fresh_copy(fixture.root());
    let fresh = run_soll(copy.path(), query, true);
    assert!(
        warm == fresh,
        "seed {seed} step {step} query {query}: warm result differs from a fresh build\nsteps: {history:?}\nwarm:  {:?}\nfresh: {:?}",
        paths(&warm),
        paths(&fresh)
    );
}

fn pick_op(rng: &mut Rng) -> usize {
    let total: usize = OP_WEIGHTS.iter().sum();
    let mut pick = rng.below(total);
    for (op, weight) in OP_WEIGHTS.iter().enumerate() {
        if pick < *weight {
            return op;
        }
        pick -= weight;
    }
    unreachable!()
}

fn run_seed(seed: u64) {
    let mut fixture = Fixture {
        dir: init_repo(),
        rng: Rng::new(seed),
        toggles: Toggles {
            tsconfig_paths: true,
            barrels: false,
            alias_to_lib: false,
            workspaces: true,
        },
        commits: 1,
        new_files: 0,
    };
    run_soll(fixture.root(), QUERIES[0], false);
    run_soll(fixture.root(), QUERIES[0], false);
    let mut history: Vec<&str> = Vec::new();
    for step in 0..STEPS {
        let op = pick_op(&mut fixture.rng);
        history.push(fixture.apply(op));
        let queries: Vec<&str> = if op == PLUGIN_OP {
            QUERIES.to_vec()
        } else {
            (0..2)
                .map(|_| QUERIES[fixture.rng.below(QUERIES.len())])
                .collect()
        };
        for query in queries {
            check(&fixture, seed, step, &history, query);
        }
    }
}

#[test]
fn warm_affected_equals_no_cache_after_random_edit_sequences() {
    let mut failed: Vec<(u64, String)> = Vec::new();
    for seed in SEEDS {
        let outcome = std::panic::catch_unwind(|| run_seed(seed));
        if let Err(payload) = outcome {
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_default();
            failed.push((seed, message));
        }
    }
    let seeds: Vec<u64> = failed.iter().map(|(seed, _)| *seed).collect();
    assert!(
        failed.is_empty(),
        "failing seeds: {seeds:?}\n{}",
        failed
            .iter()
            .map(|(_, m)| m.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn touch(root: &Path, relative: &str) {
    let file = std::fs::File::options()
        .write(true)
        .open(root.join(relative))
        .expect("open for touch");
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600))
        .expect("set mtime");
}

#[test]
fn a_touched_file_with_the_same_content_keeps_the_warm_result_equal_to_a_fresh_build() {
    let dir = init_repo();
    let root = dir.path();
    run_soll(root, QUERIES[0], false);
    run_soll(root, QUERIES[0], false);
    for index in 0..SOURCE_FILES {
        touch(root, &format!("src/f{index}.ts"));
        for query in QUERIES {
            let warm = run_soll(root, query, false);
            let copy = fresh_copy(root);
            let fresh = run_soll(copy.path(), query, true);
            assert!(
                warm == fresh,
                "touched src/f{index}.ts, query {query}: warm {:?} fresh {:?}",
                paths(&warm),
                paths(&fresh)
            );
        }
    }
}

const BASE_TOGGLES: Toggles = Toggles {
    tsconfig_paths: true,
    barrels: false,
    alias_to_lib: false,
    workspaces: true,
};

fn edit_without_commit(root: &Path, kind: &str) {
    match kind {
        "import" => write(root, "src/f3.ts", &source(3, Some(0))),
        "package.json" => write(
            root,
            "package.json",
            &package_json(Toggles {
                workspaces: false,
                ..BASE_TOGGLES
            }),
        ),
        _ => write(
            root,
            "tsconfig.json",
            &tsconfig(Toggles {
                alias_to_lib: true,
                ..BASE_TOGGLES
            }),
        ),
    }
}

#[test]
fn an_uncommitted_edit_keeps_the_warm_result_equal_to_a_fresh_build() {
    for kind in ["import", "package.json", "tsconfig.json"] {
        for staged in [false, true] {
            let dir = init_repo();
            let root = dir.path();
            run_soll(root, QUERIES[0], false);
            run_soll(root, QUERIES[0], false);
            edit_without_commit(root, kind);
            if staged {
                git(root, &["add", "-A"]);
            }
            for query in QUERIES {
                let warm = run_soll(root, query, false);
                let copy = fresh_copy(root);
                let fresh = run_soll(copy.path(), query, true);
                assert!(
                    warm == fresh,
                    "{kind} edit, staged {staged}, query {query}: warm {:?} fresh {:?}",
                    paths(&warm),
                    paths(&fresh)
                );
            }
        }
    }
}

fn set_modified(path: &Path, time: std::time::SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()))
        .set_modified(time)
        .unwrap();
}

#[test]
fn a_same_size_edit_within_the_mtime_of_the_index_keeps_the_warm_result_equal_to_a_fresh_build() {
    let dir = init_repo();
    let root = dir.path();
    run_soll(root, QUERIES[0], false);
    run_soll(root, QUERIES[0], false);
    let path = root.join("src/f3.ts");
    let original = std::fs::metadata(&path).unwrap();
    let mtime = original.modified().unwrap();
    write(root, "src/f3.ts", &source(3, Some(1)));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), original.len());
    set_modified(&path, mtime);
    set_modified(&root.join(".git/index"), mtime);
    for query in QUERIES.iter().chain(["src/f1.ts"].iter()) {
        let warm = run_soll(root, query, false);
        let copy = fresh_copy(root);
        let fresh = run_soll(copy.path(), query, true);
        assert!(
            warm == fresh,
            "query {query}: warm {:?} fresh {:?}",
            paths(&warm),
            paths(&fresh)
        );
    }
}

fn inspect_graph(root: &Path, file: &str, no_cache: bool) -> (Vec<String>, Vec<String>) {
    let mut args = vec!["inspect", file];
    if no_cache {
        args.push("--no-cache");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(&args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut value: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    value.sort_all_objects();
    let sorted = |key: &str| {
        let mut items: Vec<String> = value["data"][key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} must be an array: {value}"))
            .iter()
            .map(|item| item.to_string())
            .collect();
        items.sort();
        items
    };
    (sorted("nodes"), sorted("edges"))
}

#[test]
fn a_staged_deletion_of_the_last_file_of_a_directory_keeps_the_warm_result_equal_to_a_fresh_build()
{
    let dir = init_repo();
    let root = dir.path();
    write(root, "src/util/index.ts", "export const u = 1;\n");
    write(
        root,
        "src/f0.ts",
        "import { u } from './util';\nexport const v0 = u;\n",
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "add util"]);
    run_soll(root, QUERIES[0], false);
    run_soll(root, QUERIES[0], false);
    inspect_graph(root, "src/f0.ts", false);
    git(root, &["rm", "-q", "src/util/index.ts"]);
    assert!(!root.join("src/util").exists());
    for query in QUERIES
        .iter()
        .chain(["src/util/index.ts", "src/f0.ts"].iter())
    {
        let warm = run_soll(root, query, false);
        let copy = fresh_copy(root);
        let fresh = run_soll(copy.path(), query, true);
        assert!(
            warm == fresh,
            "query {query}: warm {:?} fresh {:?}",
            paths(&warm),
            paths(&fresh)
        );
    }
    let warm = inspect_graph(root, "src/f0.ts", false);
    let copy = fresh_copy(root);
    let fresh = inspect_graph(copy.path(), "src/f0.ts", true);
    assert!(
        warm == fresh,
        "inspect src/f0.ts: warm {warm:?} fresh {fresh:?}"
    );
}
