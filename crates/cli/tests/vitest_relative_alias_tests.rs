use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    git(root, &["init", "--quiet"]);
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "one"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .arg("--no-cache")
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn targets(root: &Path, entry: &str, specifier: &str) -> Vec<(String, String)> {
    soll(root, &["inspect", entry])["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["rawSpecifier"] == specifier)
        .map(|edge| {
            (
                edge["to"].as_str().unwrap_or("").to_owned(),
                edge["kind"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

fn affected(root: &Path, changed: &str) -> Vec<String> {
    soll(root, &["affected", "--changed", changed])["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

fn resolved(target: &str) -> Vec<(String, String)> {
    vec![(target.to_owned(), "Resolved".to_owned())]
}

#[test]
fn vitest_relative_alias_replacement_resolves_from_the_config_directory() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@app': './src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "src/main.test.ts", "@app/utils"),
        resolved("src/utils.ts")
    );
    assert!(affected(root, "src/utils.ts").contains(&"src/main.test.ts".to_owned()));
}

#[test]
fn vitest_relative_alias_replacement_in_a_nested_config_resolves_from_that_config_directory() {
    let repository = repository(&[
        (
            "packages/a/vitest.config.ts",
            "export default { test: { alias: [{ find: '@a', replacement: './src' }] } };\n",
        ),
        (
            "packages/b/vitest.config.ts",
            "export default { test: {} };\n",
        ),
        ("packages/a/src/lib/index.ts", "export const value = 1;\n"),
        (
            "packages/a/test/lib.test.ts",
            "import { value } from \"@a/lib\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "packages/a/test/lib.test.ts", "@a/lib"),
        resolved("packages/a/src/lib/index.ts")
    );
}

#[test]
fn vitest_relative_alias_replacement_prefers_the_path_next_to_the_importer() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '~helpers': './helpers' } } };\n",
        ),
        ("helpers.ts", "export const value = 1;\n"),
        ("src/helpers.ts", "export const value = 2;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"~helpers\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "src/main.test.ts", "~helpers"),
        resolved("src/helpers.ts")
    );
}

#[test]
fn vitest_root_relative_alias_replacement_keeps_its_target() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@app': 'src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "src/main.test.ts", "@app/utils"),
        resolved("src/utils.ts")
    );
}

#[test]
fn vite_relative_alias_replacement_resolves_from_the_config_directory() {
    let repository = repository(&[
        (
            "packages/app/vite.config.ts",
            "import { defineConfig } from 'vite';\nexport default defineConfig({ resolve: { alias: { '@app': './src' } } });\n",
        ),
        ("packages/app/src/utils.ts", "export const value = 1;\n"),
        (
            "packages/app/src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "packages/app/src/main.test.ts", "@app/utils"),
        resolved("packages/app/src/utils.ts")
    );
    assert!(affected(root, "packages/app/src/utils.ts")
        .contains(&"packages/app/src/main.test.ts".to_owned()));
}

#[test]
fn vitest_config_aliases_come_before_vite_config_aliases_of_the_same_directory() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@x': './vite-target' } } };\n",
        ),
        (
            "vitest.config.ts",
            "export default { test: { alias: { '@x': './vitest-target' } } };\n",
        ),
        ("vite-target.ts", "export const value = 1;\n"),
        ("vitest-target.ts", "export const value = 2;\n"),
        (
            "x.test.ts",
            "import { value } from \"@x\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "x.test.ts", "@x"),
        resolved("vitest-target.ts")
    );
}

#[test]
fn vitest_relative_alias_replacement_resolves_next_to_the_importer_only() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("pkg/sub/src/utils.ts", "export const value = 1;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
    assert!(affected(root, "pkg/sub/src/utils.ts").contains(&"pkg/sub/rel.test.ts".to_owned()));
}

#[test]
fn vite_relative_alias_replacement_resolves_next_to_the_importer_only() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("pkg/sub/src/utils.ts", "export const value = 1;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
    assert!(affected(root, "pkg/sub/src/utils.ts").contains(&"pkg/sub/rel.test.ts".to_owned()));
}

#[test]
fn vite_relative_alias_replacement_prefers_the_path_next_to_the_importer() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        ("pkg/sub/src/utils.ts", "export const value = 2;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
}
