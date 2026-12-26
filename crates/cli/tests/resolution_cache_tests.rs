//! A persistent resolution cache entry must not outlive a change of its inputs.
//!
//! The first test replays a vitest alias edit on a warm cache. The second
//! applies random sequences of config and file edits and compares the graph
//! read from the warm cache with the graph of a cold clone after every edit.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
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
}

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn init_git(root: &Path) {
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
}

fn commit_all(root: &Path, message: &str) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "--allow-empty", "-m", message]);
}

fn run_soll(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn edge_targets(envelope: &serde_json::Value, from: &str, specifier: &str) -> Vec<String> {
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|e| e["from"] == from && e["rawSpecifier"] == specifier)
        .map(|e| e["to"].as_str().unwrap().to_string())
        .collect()
}

fn affected_paths(envelope: &serde_json::Value) -> Vec<String> {
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect();
    paths.sort();
    paths
}

const LOOP_ALIAS_CONFIG: &str = r#"import { defineConfig } from "vitest/config";
const alias: Record<string, string> = {};
for (const name of ["a", "b"]) {
  alias["@demo/" + name] = "packages/" + name;
}
export default defineConfig({ resolve: { alias } });
"#;

const LITERAL_ALIAS_CONFIG: &str = r#"import { defineConfig } from "vitest/config";
export default defineConfig({ resolve: { alias: { "@demo/lib/helper": "packages/lib/src/helper" } } });
"#;

const TEST_FILE: &str = "packages/lib/src/helper.test.ts";

#[test]
fn alias_edit_replaces_cached_resolution() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    init_git(root);
    write_file(
        root,
        "package.json",
        r#"{"name":"root","private":true,"workspaces":["packages/*"]}"#,
    );
    write_file(root, "packages/lib/package.json", r#"{"name":"@demo/lib"}"#);
    write_file(
        root,
        "packages/lib/src/helper.ts",
        "export const helper = 1;\n",
    );
    write_file(root, "packages/lib/helper.ts", "export const helper = 0;\n");
    write_file(
        root,
        TEST_FILE,
        "import { helper } from \"@demo/lib/helper\";\nimport { test } from \"vitest\";\nconsole.log(helper, test);\n",
    );
    write_file(root, "vitest.config.ts", LOOP_ALIAS_CONFIG);
    commit_all(root, "init");

    let warm = run_soll(root, &["inspect", TEST_FILE]);
    assert_eq!(
        edge_targets(&warm, TEST_FILE, "@demo/lib/helper"),
        vec!["packages/lib/helper.ts"],
        "envelope: {warm}"
    );

    write_file(root, "vitest.config.ts", LITERAL_ALIAS_CONFIG);
    commit_all(root, "literal alias");

    let after = run_soll(root, &["inspect", TEST_FILE]);
    assert_eq!(
        edge_targets(&after, TEST_FILE, "@demo/lib/helper"),
        vec!["packages/lib/src/helper.ts"],
        "envelope: {after}"
    );

    let affected = run_soll(
        root,
        &["affected", "--changed", "packages/lib/src/helper.ts"],
    );
    assert!(
        affected_paths(&affected).contains(&TEST_FILE.to_string()),
        "envelope: {affected}"
    );
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const TESTS: [&str; 3] = [
    "packages/app/src/main.test.ts",
    "packages/app/src/deep/probe.test.ts",
    "packages/lib/src/helper.test.ts",
];

fn write_workspace(root: &Path) {
    write_file(
        root,
        "soll.toml",
        "[resolve]\nfile-relative = true\ntsconfig-paths = true\nworkspaces = true\npackage-imports = true\n",
    );
    write_file(
        root,
        "package.json",
        r#"{"name":"root","private":true,"workspaces":["packages/*"]}"#,
    );
    write_file(
        root,
        "packages/lib/package.json",
        r##"{"name":"@demo/lib","exports":{"./helper":"./src/helper.ts"},"imports":{"#inner":"./src/helper.ts"}}"##,
    );
    write_file(
        root,
        "packages/app/package.json",
        r##"{"name":"@demo/app","imports":{"#inner":"./src/a/shared.ts"}}"##,
    );
    for file in ["helper", "other"] {
        write_file(
            root,
            &format!("packages/lib/src/{file}.ts"),
            &format!("export const {file} = 1;\n"),
        );
    }
    for dir in ["a", "b"] {
        write_file(
            root,
            &format!("packages/app/src/{dir}/shared.ts"),
            "export const shared = 1;\n",
        );
    }
    write_file(
        root,
        "packages/app/src/probe.js",
        "export const probe = 1;\n",
    );
    write_file(
        root,
        TESTS[0],
        "import { helper } from \"@demo/lib/helper\";\nimport { shared } from \"~/shared\";\nimport { probe } from \"./probe\";\nimport { inner } from \"#inner\";\nconsole.log(helper, shared, probe, inner);\n",
    );
    write_file(
        root,
        TESTS[1],
        "import { probe } from \"../probe\";\nconsole.log(probe);\n",
    );
    write_file(
        root,
        TESTS[2],
        "import { helper } from \"@demo/lib/helper\";\nconsole.log(helper);\n",
    );
    write_file(
        root,
        "packages/app/tsconfig.json",
        r#"{"compilerOptions":{"baseUrl":".","paths":{"~/*":["src/a/*"]}}}"#,
    );
    write_file(root, "vitest.config.ts", LOOP_ALIAS_CONFIG);
}

fn apply_edit(root: &Path, rng: &mut Rng) -> String {
    match rng.below(7) {
        0 => {
            let targets = [
                "packages/lib/src/helper",
                "packages/lib/src/other",
                "packages/lib",
            ];
            let target = targets[rng.below(targets.len())];
            write_file(
                root,
                "vitest.config.ts",
                &format!(
                    "import {{ defineConfig }} from \"vitest/config\";\nexport default defineConfig({{ resolve: {{ alias: {{ \"@demo/lib/helper\": \"{target}\" }} }} }});\n"
                ),
            );
            format!("alias changed to {target}")
        }
        1 => {
            write_file(root, "vitest.config.ts", LOOP_ALIAS_CONFIG);
            "alias removed".to_string()
        }
        2 => {
            let dir = ["a", "b"][rng.below(2)];
            write_file(
                root,
                "packages/app/tsconfig.json",
                &format!(
                    "{{\"compilerOptions\":{{\"baseUrl\":\".\",\"paths\":{{\"~/*\":[\"src/{dir}/*\"]}}}}}}"
                ),
            );
            format!("tsconfig paths changed to {dir}")
        }
        3 => {
            let target = ["helper", "other"][rng.below(2)];
            let exports = if rng.below(4) == 0 {
                String::new()
            } else {
                format!(",\"exports\":{{\"./helper\":\"./src/{target}.ts\"}}")
            };
            write_file(
                root,
                "packages/lib/package.json",
                &format!(
                    "{{\"name\":\"@demo/lib\"{exports},\"imports\":{{\"#inner\":\"./src/{target}.ts\"}}}}"
                ),
            );
            format!("lib package.json exports changed to {target}")
        }
        4 => {
            let ext = ["ts", "tsx", "js", "mts"][rng.below(4)];
            let path = format!("packages/app/src/probe.{ext}");
            if root.join(&path).exists() {
                std::fs::remove_file(root.join(&path)).unwrap();
                format!("{path} removed")
            } else {
                write_file(root, &path, "export const probe = 2;\n");
                format!("{path} added")
            }
        }
        5 => {
            let dir = ["a", "b"][rng.below(2)];
            write_file(
                root,
                "packages/app/package.json",
                &format!(
                    "{{\"name\":\"@demo/app\",\"imports\":{{\"#inner\":\"./src/{dir}/shared.ts\"}}}}"
                ),
            );
            format!("app package.json imports changed to {dir}")
        }
        _ => {
            let path = "packages/app/src/b/probe.ts";
            if root.join(path).exists() {
                std::fs::remove_file(root.join(path)).unwrap();
                format!("{path} removed")
            } else {
                write_file(root, path, "export const probe = 3;\n");
                format!("{path} added")
            }
        }
    }
}

fn sorted(value: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut items = value.as_array().expect("array").clone();
    items.sort_by_key(|v| v.to_string());
    items
}

fn graph_of(root: &Path, test: &str) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let envelope = run_soll(root, &["inspect", test]);
    let data = &envelope["data"];
    (sorted(&data["edges"]), sorted(&data["nodes"]))
}

const SEQUENCES: u64 = 8;
const EDITS_PER_SEQUENCE: usize = 12;

#[test]
fn warm_graph_equals_cold_graph_over_random_edits() {
    let mut edits_checked = 0;
    for seed in 1..=SEQUENCES {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        init_git(root);
        write_workspace(root);
        commit_all(root, "init");
        for test in TESTS {
            graph_of(root, test);
        }

        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut log = Vec::new();
        for step in 0..EDITS_PER_SEQUENCE {
            log.push(apply_edit(root, &mut rng));
            commit_all(root, &format!("edit {step}"));

            let cold_dir = TempDir::new().unwrap();
            let cold = cold_dir.path().join("cold");
            let cloned = Command::new("git")
                .args(["clone", "--quiet"])
                .arg(root)
                .arg(&cold)
                .output()
                .unwrap();
            assert!(cloned.status.success());

            for test in TESTS {
                let warm_graph = graph_of(root, test);
                let cold_graph = graph_of(&cold, test);
                assert_eq!(
                    warm_graph.0,
                    cold_graph.0,
                    "seed {seed} step {step} test {test}: warm edges differ from cold edges\nedits: {log:#?}"
                );
                assert_eq!(
                    warm_graph.1,
                    cold_graph.1,
                    "seed {seed} step {step} test {test}: warm nodes differ from cold nodes\nedits: {log:#?}"
                );
            }
            edits_checked += 1;
        }
    }
    assert_eq!(edits_checked, SEQUENCES as usize * EDITS_PER_SEQUENCE);
    eprintln!("checked {SEQUENCES} sequences, {edits_checked} edits");
}
