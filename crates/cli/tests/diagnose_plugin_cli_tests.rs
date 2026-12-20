use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::Value;
use soll_cli::diagnose::{
    graph_contribution, measure_plugin_contribution, measure_plugin_contributions,
    MAX_CONCURRENT_PLUGIN_BUILDS,
};
use soll_cli::graph_builder::{build_graph_for_diagnose, DiagnoseInputs};
use soll_core::config::SollConfig;
use soll_core::plugin_config::{PluginConfig, PluginEntry};
use soll_core::vfs::{OsFs, Vfs};
use soll_graph::types::ImportGraph;
use soll_plugin::registry::PluginRegistry;
use tempfile::TempDir;

const PYTEST_FILES: [(&str, &str); 4] = [
    ("pytest.ini", "[pytest]\n"),
    ("pkg/__init__.py", ""),
    ("pkg/mod.py", "def value():\n    return 1\n"),
    (
        "tests/test_mod.py",
        "from pkg.mod import value\n\n\ndef test_value():\n    assert value() == 1\n",
    ),
];

const RUST_FILES: [(&str, &str); 4] = [
    (
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
    ),
    (
        "crates/fixture/Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("crates/fixture/src/lib.rs", "pub mod types;\n"),
    ("crates/fixture/src/types.rs", "pub struct Thing;\n"),
];

const LITERAL_IMPORT_FILES: [(&str, &str); 3] = [
    ("package.json", r#"{ "name": "acme-app", "private": true }"#),
    (
        "src/app.ts",
        "export const load = () => import(\"./lazy\");\n",
    ),
    ("src/lazy.ts", "export const lazy = 1;\n"),
];

const STATIC_IMPORT_FILES: [(&str, &str); 3] = [
    ("package.json", r#"{ "name": "acme-app", "private": true }"#),
    (
        "src/app.ts",
        "import { value } from \"./value\";\nexport const copy = value;\n",
    ),
    ("src/value.ts", "export const value = 1;\n"),
];

const VITEST_FILES: [(&str, &str); 4] = [
    ("package.json", r#"{ "name": "acme-app", "private": true }"#),
    (
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\nexport default defineConfig({\n  test: {\n    setupFiles: ['./setup.ts'],\n    include: ['**/*.test.ts'],\n  },\n});\n",
    ),
    ("setup.ts", "export function setup() {}\n"),
    ("src/b.test.ts", "test('b', () => {});\n"),
];

const JEST_FILES: [(&str, &str); 4] = [
    ("package.json", r#"{ "name": "acme-app", "private": true }"#),
    (
        "jest.config.ts",
        "export default {\n  globalSetup: \"./setup.ts\",\n  testMatch: [\"**/*.test.ts\"],\n};\n",
    ),
    ("setup.ts", "export default async function () {}\n"),
    ("src/b.test.ts", "test('b', () => {});\n"),
];

const BUN_FILES: [(&str, &str); 4] = [
    ("package.json", r#"{ "name": "acme-app", "private": true }"#),
    ("bunfig.toml", "[test]\npreload = [\"./setup.ts\"]\n"),
    ("setup.ts", "export function setupEnv() {}\n"),
    ("src/b.test.ts", "test('b', () => {});\n"),
];

const VITEST_ONLY_FILES: [(&str, &str); 6] = [
    (
        "package.json",
        r#"{ "name": "acme-app", "private": true, "devDependencies": { "vitest": "^2.0.0" } }"#,
    ),
    (
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\nexport default defineConfig({\n  test: {\n    setupFiles: ['./setup.ts'],\n    include: ['**/*.test.ts'],\n  },\n});\n",
    ),
    ("setup.ts", "export function setup() {}\n"),
    ("src/name.ts", "export const name = 'soll';\n"),
    (
        "src/greeting.ts",
        "import { name } from './name';\nexport const greeting = () => `hello ${name}`;\n",
    ),
    (
        "src/greeting.test.ts",
        "import { describe, it, expect, vi } from 'vitest';\nimport { greeting } from './greeting';\nvi.mock('./name', () => ({ name: 'mock' }));\ndescribe('greeting', () => {\n  it('greets', () => {\n    expect(greeting()).toContain('hello');\n  });\n});\n",
    ),
];

const JEST_DECLARED_FILES: [(&str, &str); 6] = [
    (
        "package.json",
        r#"{ "name": "acme-app", "private": true, "devDependencies": { "jest": "^29.0.0" } }"#,
    ),
    (
        "jest.config.js",
        "module.exports = {\n  globalSetup: './setup.js',\n  testMatch: ['**/*.test.ts'],\n};\n",
    ),
    ("setup.js", "module.exports = async function () {};\n"),
    ("src/name.ts", "export const name = 'soll';\n"),
    (
        "src/greeting.ts",
        "import { name } from './name';\nexport const greeting = () => `hello ${name}`;\n",
    ),
    (
        "src/greeting.test.ts",
        "import { greeting } from './greeting';\njest.mock('./name', () => ({ name: 'mock' }));\ndescribe('greeting', () => {\n  it('greets', () => {\n    expect(greeting()).toContain('hello');\n  });\n});\n",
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

fn repository_with(groups: &[&[(&str, &str)]]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in groups.iter().flat_map(|group| group.iter()) {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn diagnose_write(repository: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["diagnose", "--write"])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    assert!(output.status.success(), "diagnose failed: {output:?}");
    std::fs::read_to_string(repository.join("soll.toml")).expect("diagnose wrote soll.toml")
}

fn affected_files(repository: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

fn plugin_line(toml: &str, plugin: &str) -> Option<(Option<String>, bool)> {
    let lines: Vec<&str> = toml.lines().collect();
    let position = lines
        .iter()
        .position(|line| line.starts_with(&format!("{plugin} = ")))?;
    let enabled = lines[position].ends_with("true");
    let comment = position
        .checked_sub(1)
        .map(|previous| lines[previous])
        .filter(|line| line.starts_with('#') && line.to_lowercase().contains(plugin))
        .map(str::to_owned);
    Some((comment, enabled))
}

fn assert_enabled_with_evidence(toml: &str, plugin: &str) {
    let (comment, enabled) = plugin_line(toml, plugin)
        .unwrap_or_else(|| panic!("no '{plugin} =' line in the [plugins] section:\n{toml}"));
    assert!(enabled, "{plugin} must be true:\n{toml}");
    let comment = comment.unwrap_or_else(|| panic!("no evidence comment for {plugin}:\n{toml}"));
    assert!(
        comment.chars().any(|c| c.is_ascii_digit()),
        "the evidence comment has no count: {comment}"
    );
}

fn assert_plugin_run_selects(repository: &TempDir, plugin: &str, changed: &str, selected: &str) {
    let toml = diagnose_write(repository.path());
    assert_enabled_with_evidence(&toml, plugin);
    let files = affected_files(repository.path(), changed);
    assert!(
        files.iter().any(|path| path == selected),
        "{selected} must be selected when {changed} changes, got {files:?}\n{toml}"
    );
}

fn assert_disabled(toml: &str, plugins: &[&str]) {
    for plugin in plugins {
        let (_, enabled) = plugin_line(toml, plugin)
            .unwrap_or_else(|| panic!("no '{plugin} =' line in the [plugins] section:\n{toml}"));
        assert!(!enabled, "{plugin} must be false:\n{toml}");
    }
}

#[test]
fn diagnose_cli_literal_import_writes_dynamic_imports_true_with_evidence() {
    let repository = repository_with(&[&LITERAL_IMPORT_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    assert_enabled_with_evidence(&toml, "dynamic-imports");
}

#[test]
fn diagnose_cli_literal_import_toml_selects_the_importer() {
    let repository = repository_with(&[&LITERAL_IMPORT_FILES, &RUST_FILES]);

    assert_plugin_run_selects(&repository, "dynamic-imports", "src/lazy.ts", "src/app.ts");
}

#[test]
fn diagnose_cli_vitest_setup_file_writes_vitest_true_and_selects_the_test() {
    let repository = repository_with(&[&VITEST_FILES, &RUST_FILES]);

    assert_plugin_run_selects(&repository, "vitest", "setup.ts", "src/b.test.ts");
}

#[test]
fn diagnose_cli_jest_global_setup_writes_jest_true_and_selects_the_test() {
    let repository = repository_with(&[&JEST_FILES, &RUST_FILES]);

    assert_plugin_run_selects(&repository, "jest", "setup.ts", "src/b.test.ts");
}

#[test]
fn diagnose_cli_bun_preload_writes_bun_true_and_selects_the_test() {
    let repository = repository_with(&[&BUN_FILES, &RUST_FILES]);

    assert_plugin_run_selects(&repository, "bun", "setup.ts", "src/b.test.ts");
}

#[test]
fn diagnose_cli_pytest_repository_writes_python_and_pytest_true_with_evidence() {
    let repository = repository_with(&[&PYTEST_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    assert_enabled_with_evidence(&toml, "python");
    assert_enabled_with_evidence(&toml, "pytest");
}

#[test]
fn diagnose_cli_repository_without_dynamic_import_writes_dynamic_imports_false() {
    let repository = repository_with(&[&STATIC_IMPORT_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    for plugin in [
        "kotlin",
        "php",
        "gha",
        "dynamic-imports",
        "jest",
        "vitest",
        "bun",
        "python",
        "pytest",
    ] {
        let (_, enabled) = plugin_line(&toml, plugin)
            .unwrap_or_else(|| panic!("no '{plugin} =' line in the [plugins] section:\n{toml}"));
        assert!(!enabled, "{plugin} must be false:\n{toml}");
    }
}

#[test]
fn diagnose_cli_fixture_control_writes_rust_true() {
    let repository = repository_with(&[&STATIC_IMPORT_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    assert_enabled_with_evidence(&toml, "rust");
}

#[test]
fn diagnose_cli_vitest_only_repository_writes_jest_false_and_vitest_true() {
    let repository = repository_with(&[&VITEST_ONLY_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    assert_enabled_with_evidence(&toml, "vitest");
    assert_disabled(&toml, &["jest", "bun"]);
}

#[test]
fn diagnose_cli_jest_repository_writes_jest_true_and_vitest_false() {
    let repository = repository_with(&[&JEST_DECLARED_FILES, &RUST_FILES]);

    let toml = diagnose_write(repository.path());

    assert_enabled_with_evidence(&toml, "jest");
    assert_disabled(&toml, &["vitest", "bun"]);
}

fn fresh_contribution(root: &Path, full_graph: &ImportGraph, plugin: &str) -> usize {
    let disabled = PluginConfig {
        plugins: BTreeMap::from([(plugin.to_owned(), PluginEntry::Enabled(false))]),
    };
    let registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&disabled)
        .expect("a registry");
    let without_plugin =
        build_graph_for_diagnose(root, &OsFs, &registry, SollConfig::all_provisions())
            .expect("a fresh build");
    graph_contribution(full_graph, &without_plugin.result.graph)
}

#[test]
fn shared_inputs_give_the_plugin_contribution_of_a_fresh_build() {
    let repository = repository_with(&[&VITEST_FILES, &LITERAL_IMPORT_FILES, &PYTEST_FILES]);
    let root = repository.path();
    let registry = PluginRegistry::new().with_defaults();
    let full = build_graph_for_diagnose(root, &OsFs, &registry, SollConfig::all_provisions())
        .expect("the full build");
    let inputs = DiagnoseInputs::discover(root, &OsFs).expect("the shared inputs");

    for plugin in ["vitest", "dynamic-imports", "pytest"] {
        let fresh = fresh_contribution(root, &full.result.graph, plugin);
        assert!(fresh > 0, "the fixture must make {plugin} contribute");
        let shared = measure_plugin_contribution(root, &OsFs, &inputs, &full.result.graph, plugin)
            .expect("a shared measurement");
        assert_eq!(
            shared, fresh,
            "{plugin}: shared inputs differ from a fresh build"
        );
    }
}

#[test]
fn parallel_measurement_gives_the_contribution_of_a_fresh_build_for_each_plugin() {
    let repository = repository_with(&[&VITEST_FILES, &LITERAL_IMPORT_FILES, &PYTEST_FILES]);
    let root = repository.path();
    let registry = PluginRegistry::new().with_defaults();
    let full = build_graph_for_diagnose(root, &OsFs, &registry, SollConfig::all_provisions())
        .expect("the full build");
    let inputs = DiagnoseInputs::discover(root, &OsFs).expect("the shared inputs");

    let measured =
        measure_plugin_contributions(root, &OsFs, &inputs, &full.result.graph, &HashSet::new())
            .expect("the measurements");

    assert!(measured.len() >= 10, "all built-in plugins: {measured:?}");
    for (plugin, count) in &measured {
        assert_eq!(
            *count,
            fresh_contribution(root, &full.result.graph, plugin),
            "{plugin}: parallel measurement differs from a fresh build"
        );
    }
}

const WIDE_POOL_THREADS: usize = 8;

struct PoolWidthProbe {
    widths: Mutex<BTreeSet<usize>>,
}

impl PoolWidthProbe {
    fn record(&self) {
        self.widths
            .lock()
            .expect("the probe lock")
            .insert(rayon::current_num_threads());
    }
}

impl Vfs for PoolWidthProbe {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.record();
        OsFs.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.record();
        OsFs.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        OsFs.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        OsFs.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        OsFs.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        OsFs.file_size(path)
    }

    fn read_prefix(&self, path: &Path, max_bytes: usize) -> io::Result<String> {
        self.record();
        OsFs.read_prefix(path, max_bytes)
    }
}

#[test]
fn plugin_builds_run_on_a_pool_of_the_capped_width_inside_a_wider_pool() {
    let repository = repository_with(&[&VITEST_FILES, &LITERAL_IMPORT_FILES, &PYTEST_FILES]);
    let root = repository.path();
    let registry = PluginRegistry::new().with_defaults();
    let full = build_graph_for_diagnose(root, &OsFs, &registry, SollConfig::all_provisions())
        .expect("the full build");
    let inputs = DiagnoseInputs::discover(root, &OsFs).expect("the shared inputs");
    let probe = PoolWidthProbe {
        widths: Mutex::new(BTreeSet::new()),
    };
    let wide_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(WIDE_POOL_THREADS)
        .build()
        .expect("a wide pool");

    let measured = wide_pool.install(|| {
        measure_plugin_contributions(root, &probe, &inputs, &full.result.graph, &HashSet::new())
            .expect("the measurements")
    });

    assert!(measured.len() >= 10, "all built-in plugins: {measured:?}");
    assert_eq!(
        *probe.widths.lock().expect("the probe lock"),
        BTreeSet::from([MAX_CONCURRENT_PLUGIN_BUILDS]),
        "every file read of a plugin build must see the capped pool"
    );
}
