use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const CHANGED_FILE: &str = "a.ts";
const VALUE_X: &str = "export const x = 1;\n";
const VALUE_W: &str = "export const w = 1;\n";
const DEFAULT_X: &str = "const x = 1;\nexport default x;\n";
const IMPORT_W: &str = "import { w } from './index';\nconsole.log(w);\n";

struct Case {
    name: &'static str,
    sources: &'static [(&'static str, &'static str)],
    dependent_tests: &'static [&'static str],
    independent_files: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        name: "plain_named_import",
        sources: &[
            ("a.ts", VALUE_X),
            ("d.ts", VALUE_W),
            ("index.ts", "export { x } from './a';\nexport { w } from './d';\n"),
            ("use_x.test.ts", "import { x } from './index';\nconsole.log(x);\n"),
            ("use_w.test.ts", IMPORT_W),
        ],
        dependent_tests: &["use_x.test.ts"],
        independent_files: &["use_w.test.ts"],
    },
    Case {
        name: "import_alias",
        sources: &[
            ("a.ts", VALUE_X),
            ("index.ts", "export { x } from './a';\n"),
            (
                "use_alias.test.ts",
                "import { x as renamed } from './index';\nconsole.log(renamed);\n",
            ),
        ],
        dependent_tests: &["use_alias.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "type_import_alias",
        sources: &[
            ("a.ts", "export interface Shape {\n  side: number;\n}\n"),
            ("index.ts", "export type { Shape } from './a';\n"),
            (
                "use_type.test.ts",
                "import type { Shape as Square } from './index';\nexport const square: Square = { side: 1 };\n",
            ),
        ],
        dependent_tests: &["use_type.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "default_import",
        sources: &[
            ("a.ts", DEFAULT_X),
            ("index.ts", "export { default } from './a';\n"),
            (
                "use_default.test.ts",
                "import value from './index';\nconsole.log(value);\n",
            ),
        ],
        dependent_tests: &["use_default.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "default_import_by_name",
        sources: &[
            ("a.ts", DEFAULT_X),
            ("index.ts", "export { default } from './a';\n"),
            (
                "use_default.test.ts",
                "import { default as Value } from './index';\nconsole.log(Value);\n",
            ),
        ],
        dependent_tests: &["use_default.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "default_plus_named_import",
        sources: &[
            ("a.ts", DEFAULT_X),
            ("d.ts", VALUE_W),
            (
                "index.ts",
                "export { default } from './a';\nexport { w } from './d';\n",
            ),
            (
                "use_both.test.ts",
                "import value, { w } from './index';\nconsole.log(value, w);\n",
            ),
            ("use_w.test.ts", IMPORT_W),
        ],
        dependent_tests: &["use_both.test.ts"],
        independent_files: &["use_w.test.ts"],
    },
    Case {
        name: "default_reexport_by_name",
        sources: &[
            ("a.ts", DEFAULT_X),
            ("d.ts", VALUE_W),
            (
                "index.ts",
                "export { default as Named } from './a';\nexport { w } from './d';\n",
            ),
            (
                "use_named.test.ts",
                "import { Named } from './index';\nconsole.log(Named);\n",
            ),
            ("use_w.test.ts", IMPORT_W),
        ],
        dependent_tests: &["use_named.test.ts"],
        independent_files: &["use_w.test.ts"],
    },
    Case {
        name: "renamed_reexport",
        sources: &[
            ("a.ts", VALUE_X),
            ("d.ts", VALUE_W),
            (
                "index.ts",
                "export { x as y } from './a';\nexport { w } from './d';\n",
            ),
            ("use_y.test.ts", "import { y } from './index';\nconsole.log(y);\n"),
            ("use_w.test.ts", IMPORT_W),
        ],
        dependent_tests: &["use_y.test.ts"],
        independent_files: &["use_w.test.ts"],
    },
    Case {
        name: "renamed_reexport_of_barrel",
        sources: &[
            ("a.ts", VALUE_X),
            ("inner.ts", "export { x } from './a';\n"),
            ("outer.ts", "export { x as y } from './inner';\n"),
            ("use_y.test.ts", "import { y } from './outer';\nconsole.log(y);\n"),
        ],
        dependent_tests: &["use_y.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "namespace_import",
        sources: &[
            ("a.ts", VALUE_X),
            ("index.ts", "export { x } from './a';\n"),
            (
                "use_namespace.test.ts",
                "import * as ns from './index';\nconsole.log(ns.x);\n",
            ),
        ],
        dependent_tests: &["use_namespace.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "namespace_reexport",
        sources: &[
            ("a.ts", VALUE_X),
            ("index.ts", "export * as ns from './a';\n"),
            (
                "use_namespace.test.ts",
                "import { ns } from './index';\nconsole.log(ns.x);\n",
            ),
        ],
        dependent_tests: &["use_namespace.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "namespace_reexport_of_barrel",
        sources: &[
            ("a.ts", VALUE_X),
            ("inner.ts", "export { x } from './a';\n"),
            ("outer.ts", "export * as ns from './inner';\n"),
            (
                "use_namespace.test.ts",
                "import { ns } from './outer';\nconsole.log(ns.x);\n",
            ),
        ],
        dependent_tests: &["use_namespace.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "barrel_code_uses_import",
        sources: &[
            ("a.ts", "export const helper = () => 1;\n"),
            ("other.ts", "export const o = 1;\n"),
            (
                "mixed.ts",
                "import { helper } from './a';\nexport { o } from './other';\nexport const own = helper();\n",
            ),
            (
                "use_own.test.ts",
                "import { own } from './mixed';\nconsole.log(own);\n",
            ),
        ],
        dependent_tests: &["use_own.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "barrel_code_uses_unchanged_import",
        sources: &[
            ("a.ts", "export const o = 1;\n"),
            ("helper.ts", "export const helper = () => 1;\n"),
            (
                "mixed.ts",
                "import { helper } from './helper';\nexport { o } from './a';\nexport const own = helper();\n",
            ),
            ("use_o.test.ts", "import { o } from './mixed';\nconsole.log(o);\n"),
            (
                "use_own.test.ts",
                "import { own } from './mixed';\nconsole.log(own);\n",
            ),
        ],
        dependent_tests: &["use_o.test.ts"],
        independent_files: &["use_own.test.ts"],
    },
    Case {
        name: "barrel_exports_import_by_other_name",
        sources: &[
            ("a.ts", VALUE_X),
            ("d.ts", VALUE_W),
            (
                "mixed.ts",
                "import { x } from './a';\nexport { w } from './d';\nexport { x as z };\n",
            ),
            ("use_z.test.ts", "import { z } from './mixed';\nconsole.log(z);\n"),
        ],
        dependent_tests: &["use_z.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "require_call",
        sources: &[
            ("a.ts", VALUE_X),
            ("index.ts", "export { x } from './a';\n"),
            (
                "use_require.test.ts",
                "const { x } = require('./index');\nconsole.log(x);\n",
            ),
        ],
        dependent_tests: &["use_require.test.ts"],
        independent_files: &[],
    },
    Case {
        name: "side_effect_import",
        sources: &[
            ("a.ts", VALUE_X),
            ("index.ts", "export { x } from './a';\n"),
            ("use_side_effect.test.ts", "import './index';\n"),
        ],
        dependent_tests: &["use_side_effect.test.ts"],
        independent_files: &[],
    },
];

const ALIAS_COLLISION: &[(&str, &str)] = &[
    ("x.ts", VALUE_X),
    ("w.ts", VALUE_W),
    (
        "index.ts",
        "export { x } from './x';\nexport { w } from './w';\n",
    ),
    (
        "use_x_as_w.test.ts",
        "import { x as w } from './index';\nconsole.log(w);\n",
    ),
];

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

fn committed_repo(barrels: bool, sources: &[(String, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    std::fs::write(
        root.join("soll.toml"),
        format!(
            "[resolve]\nfile-relative = true\ntsconfig-paths = false\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = {barrels}\n"
        ),
    )
    .unwrap();
    for (path, content) in sources {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn selection(root: &Path, changed: &[String]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .arg("--changed")
        .args(changed)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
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

fn selection_for_changed_file_of_each_case(barrels: bool) -> BTreeSet<String> {
    let sources: Vec<(String, &str)> = CASES
        .iter()
        .flat_map(|case| {
            case.sources
                .iter()
                .map(move |(file, content)| (format!("{}/{file}", case.name), *content))
        })
        .collect();
    let changed: Vec<String> = CASES
        .iter()
        .map(|case| format!("{}/{CHANGED_FILE}", case.name))
        .collect();
    let repo = committed_repo(barrels, &sources);
    selection(repo.path(), &changed)
}

fn alias_collision_selection(changed: &str) -> BTreeSet<String> {
    let sources: Vec<(String, &str)> = ALIAS_COLLISION
        .iter()
        .map(|(file, content)| (file.to_string(), *content))
        .collect();
    let repo = committed_repo(true, &sources);
    selection(repo.path(), &[changed.to_string()])
}

fn case_paths(files_of: fn(&Case) -> &'static [&'static str]) -> BTreeSet<String> {
    CASES
        .iter()
        .flat_map(|case| {
            files_of(case)
                .iter()
                .map(move |file| format!("{}/{file}", case.name))
        })
        .collect()
}

#[test]
fn barrel_symbol_selection_contains_each_dependent_test_of_the_file_graph() {
    let dependent_tests = case_paths(|case| case.dependent_tests);

    let file_graph_selection = selection_for_changed_file_of_each_case(false);
    let barrel_selection = selection_for_changed_file_of_each_case(true);

    let unreachable: Vec<&String> = dependent_tests.difference(&file_graph_selection).collect();
    assert!(
        unreachable.is_empty(),
        "barrels = false does not select: {unreachable:?}"
    );
    let dropped: Vec<&String> = dependent_tests.difference(&barrel_selection).collect();
    assert!(
        dropped.is_empty(),
        "barrels = true drops {} of {} dependent tests: {dropped:?}",
        dropped.len(),
        dependent_tests.len()
    );
}

#[test]
fn barrel_symbol_selection_prunes_only_consumers_of_unchanged_symbols() {
    let independent_files = case_paths(|case| case.independent_files);

    let file_graph_selection = selection_for_changed_file_of_each_case(false);
    let barrel_selection = selection_for_changed_file_of_each_case(true);

    let pruned: BTreeSet<String> = file_graph_selection
        .difference(&barrel_selection)
        .cloned()
        .collect();
    assert!(barrel_selection.is_subset(&file_graph_selection));
    assert_eq!(pruned, independent_files);
}

#[test]
fn barrel_symbol_import_alias_follows_the_imported_symbol() {
    let selected = alias_collision_selection("x.ts");

    assert!(selected.contains("use_x_as_w.test.ts"), "{selected:?}");
}

#[test]
fn barrel_symbol_import_alias_ignores_an_export_with_the_alias_name() {
    let selected = alias_collision_selection("w.ts");

    assert!(!selected.contains("use_x_as_w.test.ts"), "{selected:?}");
    assert!(selected.contains("index.ts"), "{selected:?}");
}
