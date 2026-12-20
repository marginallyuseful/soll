use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const SOURCES: &[(&str, &str)] = &[
    ("src/lib/a.ts", "export const a = 1;\nexport type A = number;\n"),
    ("src/lib/b.ts", "export const b = 2;\n"),
    ("src/lib/c.ts", "export const c = 3;\n"),
    (
        "src/lib/index.ts",
        "export { a } from './a';\nexport { b } from './b';\nexport * from './c';\n",
    ),
    ("src/types.ts", "export type T = { x: number };\n"),
    (
        "src/app/main.ts",
        "import { a } from '../lib';\nimport type { T } from '../types';\nexport const m: T | number = a;\n",
    ),
    (
        "src/app/other.ts",
        "import { b } from '../lib/b';\nexport const o = b;\n",
    ),
    (
        "src/app/lazy.ts",
        "export const load = () => import('./lazy-target');\n",
    ),
    ("src/app/lazy-target.ts", "export const t = 1;\n"),
    (
        "src/features/index.ts",
        "export { m } from '../app/main';\nexport { o } from '../app/other';\n",
    ),
    (
        "src/features/page.ts",
        "import { m } from './index';\nexport const p = m;\n",
    ),
    (
        "src/features/page.test.ts",
        "import { p } from './page';\nimport { t } from '../app/lazy-target';\ntest('p', () => expect(p + t).toBe(2));\n",
    ),
    (
        "src/lib/a.test.ts",
        "import { a } from './a';\ntest('a', () => expect(a).toBe(1));\n",
    ),
    (
        "src/lib/b.test.ts",
        "import { b } from './index';\ntest('b', () => expect(b).toBe(2));\n",
    ),
];

const BARREL_RELATED: &[&str] = &[
    "src/lib/a.ts",
    "src/lib/b.ts",
    "src/lib/c.ts",
    "src/lib/index.ts",
    "src/app/main.ts",
    "src/app/other.ts",
    "src/features/index.ts",
];

const PHASES_OF_A_REBUILD: &[&str] = &["factsUs", "baseGraphUs", "reducersUs"];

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

fn read_file(root: &Path, relative: &str) -> String {
    std::fs::read_to_string(root.join(relative)).unwrap()
}

fn affected_envelope(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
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

fn affected_paths(envelope: &serde_json::Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect()
}

fn rebuild_phase_us(envelope: &serde_json::Value) -> u64 {
    PHASES_OF_A_REBUILD
        .iter()
        .map(|key| envelope["timing"]["phases"][key].as_u64().unwrap())
        .sum()
}

fn changed_args<'a>(changed: &'a [String], task: &'a str) -> Vec<&'a str> {
    let mut args = vec!["--task", task];
    for path in changed {
        args.push("--changed");
        args.push(path);
    }
    args
}

fn committed_repository_with_a_warm_cache() -> TempDir {
    committed_repository_with_files_and_a_warm_cache(&[])
}

fn committed_repository_with_files_and_a_warm_cache(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new().unwrap();
    let root = repository.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["config", "user.name", "fixture"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write_file(
        root,
        "soll.toml",
        "[resolve]\nfile-relative = true\nworkspaces = true\npackage-manager = false\n",
    );
    write_file(
        root,
        "package.json",
        r#"{ "name": "fixture", "private": true }"#,
    );
    for (path, content) in SOURCES.iter().chain(extra) {
        write_file(root, path, content);
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "initial"]);
    let warm = vec!["src/lib/a.ts".to_string()];
    affected_envelope(root, &changed_args(&warm, "typecheck"));
    affected_envelope(root, &changed_args(&warm, "typecheck"));
    repository
}

fn overlay_and_fresh(
    root: &Path,
    changed: &[String],
    task: &str,
) -> (BTreeSet<String>, u64, BTreeSet<String>) {
    let args = changed_args(changed, task);
    let overlay = affected_envelope(root, &args);
    let mut fresh_args = vec!["--no-cache"];
    fresh_args.extend(args);
    let fresh = affected_envelope(root, &fresh_args);
    (
        affected_paths(&overlay),
        rebuild_phase_us(&overlay),
        affected_paths(&fresh),
    )
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

fn relative_specifier(from: &str, to: &str) -> String {
    let from_dir: Vec<&str> = from
        .rsplit_once('/')
        .map_or(vec![], |(dir, _)| dir.split('/').collect());
    let to_parts: Vec<&str> = to.trim_end_matches(".ts").split('/').collect();
    let common = from_dir
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); from_dir.len() - common];
    if parts.is_empty() {
        parts.push(".".to_string());
    }
    parts.extend(to_parts[common..].iter().map(|part| part.to_string()));
    parts.join("/")
}

fn without_import_lines(content: &str) -> String {
    content
        .lines()
        .filter(|line| !line.starts_with("import ") && !line.contains(" from '"))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn edit(rng: &mut Rng, root: &Path, path: &str, serial: usize) {
    let content = read_file(root, path);
    let target = SOURCES[rng.below(SOURCES.len())].0;
    let specifier = relative_specifier(path, target);
    let edited = match rng.below(8) {
        0 => format!("{content}\n"),
        1 => format!("{content}export const extra{serial} = {serial};\n"),
        2 => format!("{content}export * from '{specifier}';\n"),
        3 => format!("{content}import '{specifier}';\n"),
        4 => format!("{content}import type * as ns{serial} from '{specifier}';\n"),
        5 => format!("{content}export const lazy{serial} = () => import('{specifier}');\n"),
        6 => without_import_lines(&content),
        _ => format!("{content}export {{ extra{serial} }} from '{specifier}';\n"),
    };
    write_file(root, path, &edited);
}

#[test]
fn a_warm_committed_run_reports_zero_rebuild_phases() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();

    let envelope = affected_envelope(root, &["--changed", "src/lib/a.ts"]);

    assert_eq!(rebuild_phase_us(&envelope), 0);
}

#[test]
fn a_blank_line_edit_takes_the_overlay_path_and_matches_the_fresh_build() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );
    let changed = vec!["src/app/lazy-target.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert_eq!(
        rebuild_us, 0,
        "the overlay path runs no facts, base graph or reducers"
    );
    assert_eq!(overlay, fresh);
    assert!(overlay.contains("src/features/page.test.ts"));
}

#[test]
fn a_staged_edit_takes_the_overlay_path() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "src/types.ts",
        "export type T = { x: number; y: number };\n",
    );
    git(root, &["add", "src/types.ts"]);
    let changed = vec!["src/types.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert_eq!(rebuild_us, 0);
    assert_eq!(overlay, fresh);
}

#[test]
fn a_dirty_file_outside_the_changed_set_keeps_the_full_rebuild() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "src/app/other.ts",
        "import { t } from './lazy-target';\nexport const o = t;\n",
    );
    let changed = vec!["src/app/lazy-target.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert_eq!(overlay, fresh);
    assert!(overlay.contains("src/app/other.ts"));
}

#[test]
fn a_dirty_config_file_keeps_the_full_rebuild() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "package.json",
        r#"{ "name": "fixture", "private": true, "version": "1.0.0" }"#,
    );
    let changed = vec!["src/lib/a.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert_eq!(overlay, fresh);
}

const PRESET_FIXTURE: &[(&str, &str)] = &[
    (
        "jest.config.ts",
        "module.exports = { preset: './tooling/base' };\n",
    ),
    (
        "tooling/base.ts",
        "module.exports = { testMatch: ['**/never.spec.ts'] };\n",
    ),
    (
        "tooling/checks/unit.test.ts",
        "test('unit', () => expect(1).toBe(1));\n",
    ),
];

#[test]
fn a_dirty_preset_file_with_an_unusual_name_keeps_the_full_rebuild() {
    let repository = committed_repository_with_files_and_a_warm_cache(PRESET_FIXTURE);
    let root = repository.path();
    write_file(
        root,
        "tooling/base.ts",
        "module.exports = { testMatch: ['**/*.test.ts'] };\n",
    );
    let changed = vec!["tooling/base.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "test");

    assert!(fresh.contains("tooling/checks/unit.test.ts"));
    assert_eq!(overlay, fresh);
    assert!(rebuild_us > 0);
}

#[test]
fn the_overlay_fallback_names_a_preset_file_with_an_unusual_name() {
    let repository = committed_repository_with_files_and_a_warm_cache(PRESET_FIXTURE);
    let root = repository.path();
    write_file(
        root,
        "tooling/base.ts",
        "module.exports = { testMatch: ['**/*.test.ts'] };\n",
    );

    let envelope = affected_envelope(root, &["--changed", "tooling/base.ts"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("config-input"));
}

const RESOLVE_TOML: &str =
    "[resolve]\nfile-relative = true\nworkspaces = true\npackage-manager = false\n";

fn fallback_with_plugin_config(plugin_toml: &str) -> (Option<String>, u64) {
    let soll_toml = format!("{RESOLVE_TOML}\n{plugin_toml}");
    let repository =
        committed_repository_with_files_and_a_warm_cache(&[("soll.toml", soll_toml.as_str())]);
    let root = repository.path();
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );

    let envelope = affected_envelope(root, &["--changed", "src/app/lazy-target.ts"]);

    (fallback_of(&envelope), rebuild_phase_us(&envelope))
}

#[test]
fn a_generated_plugin_with_files_keeps_the_full_rebuild() {
    let (fallback, rebuild_us) =
        fallback_with_plugin_config("[plugins.generated]\nfiles = [\"dist/*.js\"]\n");

    assert_eq!(fallback.as_deref(), Some("generated-plugin"));
    assert!(rebuild_us > 0);
}

#[test]
fn a_generated_sources_rule_keeps_the_full_rebuild() {
    let (fallback, rebuild_us) = fallback_with_plugin_config(
        "[plugins.generated-sources]\nrules = [\n  { output = \"src/gen/{path}.ts\", sources = [\"schema/{path}.json\"] },\n]\n",
    );

    assert_eq!(fallback.as_deref(), Some("generated-plugin"));
    assert!(rebuild_us > 0);
}

#[test]
fn a_generated_plugin_without_files_takes_the_overlay() {
    let (fallback, rebuild_us) = fallback_with_plugin_config("[plugins.generated]\nfiles = []\n");

    assert_eq!(fallback, None);
    assert_eq!(rebuild_us, 0);
}

#[test]
fn a_dirty_soll_toml_keeps_the_full_rebuild() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "soll.toml",
        "[resolve]\nfile-relative = true\nworkspaces = true\npackage-manager = false\n\n",
    );
    let changed = vec!["src/lib/a.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert_eq!(overlay, fresh);
}

#[test]
fn a_deleted_tracked_file_keeps_the_full_rebuild() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    std::fs::remove_file(root.join("src/lib/c.ts")).unwrap();
    let changed = vec!["src/lib/a.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert_eq!(overlay, fresh);
}

#[test]
fn a_staged_new_file_keeps_the_full_rebuild() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "src/lib/d.ts",
        "import { a } from './a';\nexport const d = a;\n",
    );
    git(root, &["add", "src/lib/d.ts"]);
    let changed = vec!["src/lib/a.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert_eq!(overlay, fresh);
    assert!(overlay.contains("src/lib/d.ts"));
}

fn repository_with_an_untracked_importee() -> (TempDir, Vec<String>) {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(root, "src/lib/new.ts", "export const n = 4;\n");
    write_file(
        root,
        "src/app/lazy-target.ts",
        "import { n } from '../lib/new';\nexport const t = n;\n",
    );
    let changed = vec![
        "src/lib/new.ts".to_string(),
        "src/app/lazy-target.ts".to_string(),
    ];
    (repository, changed)
}

fn overlay_and_fresh_envelopes(
    root: &Path,
    changed: &[String],
    flags: &[&str],
) -> (serde_json::Value, serde_json::Value) {
    let mut args = changed_args(changed, "typecheck");
    args.extend_from_slice(flags);
    let overlay = affected_envelope(root, &args);
    let mut fresh_args = vec!["--no-cache"];
    fresh_args.extend(args);
    (overlay, affected_envelope(root, &fresh_args))
}

#[test]
fn an_untracked_new_file_keeps_the_full_rebuild() {
    let (repository, changed) = repository_with_an_untracked_importee();

    let (envelope, fresh) =
        overlay_and_fresh_envelopes(repository.path(), &changed, &["--include-untracked"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("graph-key"));
    assert!(rebuild_phase_us(&envelope) > 0);
    assert_eq!(affected_paths(&envelope), affected_paths(&fresh));
    assert!(affected_paths(&envelope).contains("src/lib/new.ts"));
}

#[test]
fn an_untracked_new_file_outside_the_graph_takes_the_overlay() {
    let (repository, changed) = repository_with_an_untracked_importee();

    let (envelope, fresh) = overlay_and_fresh_envelopes(repository.path(), &changed, &[]);

    assert!(fallback_of(&envelope).is_none());
    assert_eq!(rebuild_phase_us(&envelope), 0);
    assert_eq!(affected_paths(&envelope), affected_paths(&fresh));
    assert!(!affected_paths(&envelope).contains("src/lib/new.ts"));
}

#[test]
fn the_overlay_affected_set_equals_the_fresh_build_over_generated_edit_scripts() {
    let mut rng = Rng(0x5011_0a77_1e5c_0de1);
    let mut overlay_runs = 0;
    for script in 0..24 {
        let repository = committed_repository_with_a_warm_cache();
        let root = repository.path();
        let mut modified: Vec<String> = Vec::new();
        for _ in 0..=rng.below(3) {
            let path = SOURCES[rng.below(SOURCES.len())].0.to_string();
            if !modified.contains(&path) {
                modified.push(path);
            }
        }
        for (serial, path) in modified.iter().enumerate() {
            edit(&mut rng, root, path, script * 10 + serial);
        }
        let mut changed = modified.clone();
        if rng.below(3) == 0 {
            changed.push(SOURCES[rng.below(SOURCES.len())].0.to_string());
        }
        changed.sort();
        changed.dedup();
        let barrel_related = modified
            .iter()
            .any(|path| BARREL_RELATED.contains(&path.as_str()));

        for task in ["typecheck", "test"] {
            let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, task);
            assert!(
                overlay.is_superset(&fresh),
                "script {script} {task}: overlay lost {:?}; modified {modified:?}",
                fresh.difference(&overlay).collect::<Vec<_>>()
            );
            if !barrel_related {
                assert_eq!(
                    overlay, fresh,
                    "script {script} {task}: modified {modified:?}, changed {changed:?}"
                );
            }
            if rebuild_us == 0 {
                overlay_runs += 1;
            }
        }
    }
    assert_eq!(
        overlay_runs, 48,
        "every script edits tracked source files only"
    );
}

fn fallback_of(envelope: &serde_json::Value) -> Option<String> {
    envelope["timing"]["overlayFallback"]
        .as_str()
        .map(str::to_string)
}

#[test]
fn the_overlay_fallback_is_null_for_a_clean_tree() {
    let repository = committed_repository_with_a_warm_cache();

    let envelope = affected_envelope(repository.path(), &["--changed", "src/lib/a.ts"]);

    assert!(envelope["timing"]["overlayFallback"].is_null());
}

#[test]
fn the_overlay_fallback_is_null_when_the_overlay_is_taken() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );

    let envelope = affected_envelope(root, &["--changed", "src/app/lazy-target.ts"]);

    assert_eq!(rebuild_phase_us(&envelope), 0);
    assert!(envelope["timing"]["overlayFallback"].is_null());
}

#[test]
fn the_overlay_fallback_names_a_dirty_path_outside_changed() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(root, "src/app/other.ts", "export const o = 1;\n");

    let envelope = affected_envelope(root, &["--changed", "src/app/lazy-target.ts"]);

    assert_eq!(
        fallback_of(&envelope).as_deref(),
        Some("dirty-outside-changed")
    );
    assert!(rebuild_phase_us(&envelope) > 0);
}

#[test]
fn the_overlay_fallback_names_a_config_input() {
    let repository = committed_repository_with_files_and_a_warm_cache(&[(
        "vitest.config.ts",
        "export default { test: { include: ['src/**/*.test.ts'] } };\n",
    )]);
    let root = repository.path();
    write_file(
        root,
        "vitest.config.ts",
        "export default { test: { include: ['src/**/*.spec.ts'] } };\n",
    );

    let envelope = affected_envelope(root, &["--changed", "vitest.config.ts"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("config-input"));
}

#[test]
fn the_overlay_fallback_names_a_dirty_manifest_as_not_a_source_edit() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "package.json",
        r#"{ "name": "fixture", "private": true, "version": "1.0.0" }"#,
    );

    let envelope = affected_envelope(root, &["--changed", "package.json"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("not-source-edit"));
}

#[test]
fn the_overlay_fallback_names_a_dirty_non_source_file() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    std::fs::remove_file(root.join("src/lib/c.ts")).unwrap();

    let envelope = affected_envelope(root, &["--changed", "src/lib/c.ts"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("not-source-edit"));
}

#[test]
fn the_overlay_fallback_names_a_missing_cached_graph() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    let cache = std::fs::read_dir(root.join(".git/soll/manifests"))
        .unwrap()
        .count();
    assert!(cache > 0);
    std::fs::remove_dir_all(root.join(".git/soll/manifests")).unwrap();
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );

    let envelope = affected_envelope(root, &["--changed", "src/app/lazy-target.ts"]);

    assert_eq!(fallback_of(&envelope).as_deref(), Some("no-cached-graph"));
}

fn run_with_reason(root: &Path, changed: &[String], task: &str) -> Option<String> {
    let args = changed_args(changed, task);
    let overlay = affected_envelope(root, &args);
    let mut fresh_args = vec!["--no-cache"];
    fresh_args.extend(args);
    let fresh = affected_envelope(root, &fresh_args);
    assert!(affected_paths(&overlay).is_superset(&affected_paths(&fresh)));
    let reason = fallback_of(&overlay);
    assert_eq!(
        reason.is_none(),
        rebuild_phase_us(&overlay) == 0,
        "the reason and the rebuild phases must agree: {reason:?}"
    );
    reason
}

fn edit_script(rng: &mut Rng, root: &Path, script: usize) -> Vec<String> {
    let mut modified: Vec<String> = Vec::new();
    for _ in 0..=rng.below(3) {
        let path = SOURCES[rng.below(SOURCES.len())].0.to_string();
        if !modified.contains(&path) {
            modified.push(path);
        }
    }
    for (serial, path) in modified.iter().enumerate() {
        edit(rng, root, path, script * 10 + serial);
    }
    modified.sort();
    modified
}

fn summary(reasons: &[Option<String>]) -> String {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for reason in reasons {
        *counts
            .entry(reason.clone().unwrap_or_else(|| "overlay".to_string()))
            .or_default() += 1;
    }
    format!("{} runs: {counts:?}", reasons.len())
}

fn assert_all_overlay(label: &str, reasons: &[Option<String>]) {
    let taken = reasons.iter().filter(|reason| reason.is_none()).count();
    eprintln!(
        "{label}: {taken} of {} runs took the overlay",
        reasons.len()
    );
    assert_eq!(taken, reasons.len(), "{label}: {}", summary(reasons));
}

fn sequential_loop(between: impl Fn(&Path, &[String])) -> Vec<Option<String>> {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    let mut rng = Rng(0x5011_0a77_1e5c_0de1);
    let mut reasons = Vec::new();
    for script in 0..24 {
        let changed = edit_script(&mut rng, root, script);
        between(root, &changed);
        for task in ["typecheck", "test"] {
            reasons.push(run_with_reason(root, &changed, task));
        }
        git(root, &["checkout", "--", "."]);
    }
    reasons
}

#[test]
fn a_sequential_loop_with_checkout_between_edit_scripts_takes_the_overlay_every_time() {
    let reasons = sequential_loop(|_, _| {});

    assert_all_overlay("checkout loop", &reasons);
}

#[test]
fn a_sequential_loop_with_touched_clean_files_takes_the_overlay_every_time() {
    let reasons = sequential_loop(|root, changed| {
        for (path, _) in SOURCES {
            if !changed.iter().any(|edited| edited == path) {
                let file = std::fs::File::options()
                    .write(true)
                    .open(root.join(path))
                    .unwrap();
                file.set_modified(std::time::SystemTime::now()).unwrap();
            }
        }
    });

    assert_all_overlay("touch loop", &reasons);
}

#[test]
fn a_sequential_loop_with_stash_and_pop_takes_the_overlay_every_time() {
    let reasons = sequential_loop(|root, _| {
        git(root, &["stash"]);
        git(root, &["stash", "pop"]);
    });

    assert_all_overlay("stash loop", &reasons);
}

fn rewrite_unchanged(root: &Path, path: &str) {
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_file(root, path, &read_file(root, path));
}

#[test]
fn a_clean_file_rewritten_with_the_same_content_does_not_block_the_overlay() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    rewrite_unchanged(root, "src/lib/c.ts");
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );

    let envelope = affected_envelope(root, &["--changed", "src/app/lazy-target.ts"]);

    assert!(envelope["timing"]["overlayFallback"].is_null());
    assert_eq!(rebuild_phase_us(&envelope), 0);
}

#[test]
fn a_rewrite_with_the_same_content_that_checkout_keeps_does_not_block_the_next_script() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    rewrite_unchanged(root, "src/lib/c.ts");
    git(root, &["checkout", "--", "."]);
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );
    let changed = vec!["src/app/lazy-target.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert_eq!(rebuild_us, 0);
    assert_eq!(overlay, fresh);
}

#[test]
fn a_same_size_edit_with_the_restored_mtime_gives_the_fresh_affected_set() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    let before = read_file(root, "src/lib/c.ts");
    let edited = before.replace("= 3", "= 4");
    assert_eq!(before.len(), edited.len());
    let mtime = std::fs::metadata(root.join("src/lib/c.ts"))
        .unwrap()
        .modified()
        .unwrap();
    write_file(root, "src/lib/c.ts", &edited);
    std::fs::File::options()
        .write(true)
        .open(root.join("src/lib/c.ts"))
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let changed = vec!["src/lib/c.ts".to_string()];

    let (overlay, _, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert_eq!(overlay, fresh);
    assert!(overlay.contains("src/lib/c.ts"));
}

const ALIAS_TSCONFIG: &str =
    r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@app/*": ["src/app/*"] } } }"#;

const ALIAS_FIXTURE: &[(&str, &str)] = &[
    ("tsconfig.json", ALIAS_TSCONFIG),
    (
        "src/features/aliased.ts",
        "import { t } from '@app/lazy-target';\nexport const x = t;\n",
    ),
];

#[test]
fn an_edit_of_a_file_behind_a_path_alias_takes_the_overlay_and_matches_the_fresh_build() {
    let repository = committed_repository_with_files_and_a_warm_cache(ALIAS_FIXTURE);
    let root = repository.path();
    write_file(
        root,
        "src/app/lazy-target.ts",
        &format!("{}\n", read_file(root, "src/app/lazy-target.ts")),
    );
    let changed = vec!["src/app/lazy-target.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert_eq!(rebuild_us, 0);
    assert!(
        overlay.contains("src/features/aliased.ts"),
        "the alias import is an edge in the cached graph: {overlay:?}"
    );
    assert_eq!(overlay, fresh);
}

#[test]
fn a_dirty_tsconfig_that_retargets_an_alias_keeps_the_full_rebuild() {
    let repository = committed_repository_with_files_and_a_warm_cache(ALIAS_FIXTURE);
    let root = repository.path();
    write_file(
        root,
        "tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@app/*": ["src/elsewhere/*"] } } }"#,
    );
    let changed = vec!["src/app/lazy-target.ts".to_string()];

    let (overlay, rebuild_us, fresh) = overlay_and_fresh(root, &changed, "typecheck");

    assert!(rebuild_us > 0);
    assert!(
        !fresh.contains("src/features/aliased.ts"),
        "the retargeted alias no longer reaches lazy-target: {fresh:?}"
    );
    assert_eq!(overlay, fresh);
    let envelope = affected_envelope(root, &changed_args(&changed, "typecheck"));
    assert_eq!(
        fallback_of(&envelope).as_deref(),
        Some("dirty-outside-changed")
    );
}
