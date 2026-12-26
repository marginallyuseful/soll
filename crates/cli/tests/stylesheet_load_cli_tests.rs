use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const PACKAGE: (&str, &str) = (
    "package.json",
    r#"{ "name": "stylesheet-fixture", "private": true }"#,
);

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let root = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in std::iter::once(&PACKAGE).chain(files) {
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root.path(), &["init", "--quiet"]);
    git(root.path(), &["add", "--all"]);
    git(root.path(), &["commit", "--quiet", "-m", "fixture"]);
    root
}

fn soll(root: &Path, command: &str, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg(command)
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn paths(value: &Value, field: &str) -> BTreeSet<String> {
    value["data"][field]
        .as_array()
        .unwrap_or_else(|| panic!("the data has no {field}: {value}"))
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .map(str::to_owned)
        .collect()
}

fn selected(root: &Path, changed: &str) -> BTreeSet<String> {
    paths(&soll(root, "affected", &["--changed", changed]), "files")
}

fn set(entries: &[&str]) -> BTreeSet<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

#[test]
fn a_sass_use_selects_the_test_through_a_partial() {
    let root = repository(&[
        ("src/button.test.ts", "import './button.scss';\n"),
        (
            "src/button.scss",
            "@use \"theme\";\n.a { color: theme.$c; }\n",
        ),
        ("src/_theme.scss", "$c: red;\n"),
        ("src/_unused.scss", "$u: 1;\n"),
    ]);
    assert_eq!(
        selected(root.path(), "src/_theme.scss"),
        set(&["src/_theme.scss", "src/button.scss", "src/button.test.ts"])
    );
    assert_eq!(
        selected(root.path(), "src/_unused.scss"),
        set(&["src/_unused.scss"])
    );
}

#[test]
fn a_sass_forward_selects_the_test_through_a_folder_index() {
    let root = repository(&[
        ("src/page.test.ts", "import './page.scss';\n"),
        ("src/page.scss", "@forward \"tokens\";\n"),
        ("src/tokens/_index.scss", "@forward \"./colors\";\n"),
        ("src/tokens/_colors.scss", "$c: red;\n"),
    ]);
    for changed in ["src/tokens/_index.scss", "src/tokens/_colors.scss"] {
        assert!(
            selected(root.path(), changed).contains("src/page.test.ts"),
            "{changed}"
        );
    }
}

#[test]
fn a_sass_import_selects_the_test_through_an_omitted_extension() {
    let root = repository(&[
        ("src/site.test.ts", "import './site.scss';\n"),
        (
            "src/site.scss",
            "@import \"one\", './two';\n@import 'plain.css';\n",
        ),
        ("src/_one.scss", "$a: 1;\n"),
        ("src/two.scss", "$b: 2;\n"),
    ]);
    for changed in ["src/_one.scss", "src/two.scss"] {
        assert!(
            selected(root.path(), changed).contains("src/site.test.ts"),
            "{changed}"
        );
    }
}

#[test]
fn a_less_import_selects_the_test_through_an_omitted_extension() {
    let root = repository(&[
        ("src/card.test.ts", "import './card.less';\n"),
        (
            "src/card.less",
            "@import \"vars\";\n@import (reference) \"./mixins.less\";\n",
        ),
        ("src/vars.less", "@a: 1;\n"),
        ("src/mixins.less", ".m() {}\n"),
    ]);
    for changed in ["src/vars.less", "src/mixins.less"] {
        assert!(
            selected(root.path(), changed).contains("src/card.test.ts"),
            "{changed}"
        );
    }
}

#[test]
fn a_static_load_path_of_the_vite_config_selects_the_test() {
    let root = repository(&[
        (
            "vite.config.ts",
            "export default { css: { preprocessorOptions: { scss: { loadPaths: ['styles'] } } } };\n",
        ),
        ("src/menu.test.ts", "import './menu.scss';\n"),
        ("src/menu.scss", "@use \"colors\";\n"),
        ("styles/_colors.scss", "$c: red;\n"),
    ]);
    assert!(selected(root.path(), "styles/_colors.scss").contains("src/menu.test.ts"));
}

#[test]
fn a_computed_load_path_gives_a_diagnostic() {
    let root = repository(&[
        (
            "vite.config.ts",
            "const dir = process.env.STYLES;\nexport default { css: { preprocessorOptions: { scss: { loadPaths: [dir] } } } };\n",
        ),
        ("src/menu.test.ts", "import './menu.scss';\n"),
        ("src/menu.scss", "@use \"colors\";\n"),
        ("styles/_colors.scss", "$c: red;\n"),
    ]);
    let envelope = soll(
        root.path(),
        "affected",
        &["--changed", "styles/_colors.scss"],
    );
    assert!(
        envelope["errors"].to_string().contains("load paths"),
        "{envelope}"
    );
}

#[test]
fn a_deleted_partial_selects_the_test_from_the_base_tree() {
    let root = repository(&[
        ("src/button.test.ts", "import './button.scss';\n"),
        ("src/button.scss", "@use \"theme\";\n"),
        ("src/_theme.scss", "$c: red;\n"),
    ]);
    git(root.path(), &["rm", "--quiet", "src/_theme.scss"]);
    git(root.path(), &["commit", "--quiet", "-m", "delete"]);
    let envelope = soll(root.path(), "affected", &["--base", "HEAD~1"]);
    assert!(
        paths(&envelope, "files").contains("src/button.test.ts"),
        "{envelope}"
    );
}

#[test]
fn a_ts_edge_of_main_to_a_partial_stays() {
    let root = repository(&[
        ("src/direct.test.ts", "import './_theme.scss';\n"),
        ("src/button.test.ts", "import './button.scss';\n"),
        ("src/button.scss", "@use \"theme\";\n"),
        ("src/_theme.scss", "$c: red;\n"),
    ]);
    let inspected = soll(root.path(), "inspect", &["src/direct.test.ts"]);
    let edges = inspected["data"]["edges"].to_string();
    assert!(
        edges.contains("\"rawSpecifier\":\"./_theme.scss\""),
        "{edges}"
    );
    assert_eq!(
        selected(root.path(), "src/_theme.scss"),
        set(&[
            "src/_theme.scss",
            "src/button.scss",
            "src/button.test.ts",
            "src/direct.test.ts"
        ])
    );
}

struct Lookup {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    load_paths: &'static str,
    entry: &'static str,
    loaded: &'static [&'static str],
}

const LOOKUPS: &[Lookup] = &[
    Lookup {
        name: "S1 use partial",
        files: &[
            ("src/entry.scss", "@use \"theme\";"),
            ("src/_theme.scss", ".a{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/_theme.scss"],
    },
    Lookup {
        name: "S2 use with theme.scss and _theme.scss",
        files: &[
            ("src/entry.scss", "@use \"theme\";"),
            ("src/theme.scss", ".a{}"),
            ("src/_theme.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/_theme.scss", "src/theme.scss"],
    },
    Lookup {
        name: "S3 import with an extension, both files",
        files: &[
            ("src/entry.scss", "@import \"theme.scss\";"),
            ("src/theme.scss", ".a{}"),
            ("src/_theme.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/_theme.scss", "src/theme.scss"],
    },
    Lookup {
        name: "S4 forward folder index partial",
        files: &[
            ("src/entry.scss", "@forward \"tokens\";"),
            ("src/tokens/_index.scss", ".a{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/tokens/_index.scss"],
    },
    Lookup {
        name: "S5 folder index and index.scss",
        files: &[
            ("src/entry.scss", "@forward \"tokens\";"),
            ("src/tokens/index.scss", ".a{}"),
            ("src/tokens/_index.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/tokens/_index.scss", "src/tokens/index.scss"],
    },
    Lookup {
        name: "S6 file wins over folder",
        files: &[
            ("src/entry.scss", "@use \"tokens\";"),
            ("src/tokens.scss", ".a{}"),
            ("src/tokens/_index.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/tokens.scss"],
    },
    Lookup {
        name: "S7 partial file wins over folder",
        files: &[
            ("src/entry.scss", "@use \"tokens\";"),
            ("src/_tokens.scss", ".a{}"),
            ("src/tokens/_index.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/_tokens.scss"],
    },
    Lookup {
        name: "S8 import list with an omitted extension",
        files: &[
            ("src/entry.scss", "@import \"one\", \"./two\";"),
            ("src/_one.scss", ".a{}"),
            ("src/two.scss", ".b{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/_one.scss", "src/two.scss"],
    },
    Lookup {
        name: "S9 import of a css name is plain css",
        files: &[
            ("src/entry.scss", "@import \"plain.css\";"),
            ("src/plain.css", ".a{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &[],
    },
    Lookup {
        name: "S10 use finds a css file",
        files: &[
            ("src/entry.scss", "@use \"plain\";"),
            ("src/plain.css", ".a{}"),
        ],
        load_paths: "",
        entry: "src/entry.scss",
        loaded: &["src/plain.css"],
    },
    Lookup {
        name: "S11 load path",
        files: &[
            ("src/entry.scss", "@use \"colors\";"),
            ("src/styles/_colors.scss", ".a{}"),
        ],
        load_paths: "'src/styles'",
        entry: "src/entry.scss",
        loaded: &["src/styles/_colors.scss"],
    },
    Lookup {
        name: "S12 relative wins over a load path",
        files: &[
            ("src/entry.scss", "@use \"colors\";"),
            ("src/_colors.scss", ".a{}"),
            ("src/styles/_colors.scss", ".b{}"),
        ],
        load_paths: "'src/styles'",
        entry: "src/entry.scss",
        loaded: &["src/_colors.scss"],
    },
    Lookup {
        name: "S13 two load paths, the first wins",
        files: &[
            ("src/entry.scss", "@use \"colors\";"),
            ("a/_colors.scss", ".a{}"),
            ("b/_colors.scss", ".b{}"),
        ],
        load_paths: "'a', 'b'",
        entry: "src/entry.scss",
        loaded: &["a/_colors.scss"],
    },
    Lookup {
        name: "S14 load path folder index",
        files: &[
            ("src/entry.scss", "@use \"tokens\";"),
            ("styles/tokens/_index.scss", ".a{}"),
        ],
        load_paths: "'styles'",
        entry: "src/entry.scss",
        loaded: &["styles/tokens/_index.scss"],
    },
    Lookup {
        name: "S15 parent relative",
        files: &[
            ("src/deep/entry.scss", "@use \"../shared\";"),
            ("src/_shared.scss", ".a{}"),
        ],
        load_paths: "",
        entry: "src/deep/entry.scss",
        loaded: &["src/_shared.scss"],
    },
    Lookup {
        name: "L1 omitted extension",
        files: &[
            ("src/entry.less", "@import \"vars\";"),
            ("src/vars.less", "@a: 1;"),
        ],
        load_paths: "",
        entry: "src/entry.less",
        loaded: &["src/vars.less"],
    },
    Lookup {
        name: "L3 underscore partial is not used",
        files: &[
            ("src/entry.less", "@import \"vars\";"),
            ("src/_vars.less", "@a: 1;"),
        ],
        load_paths: "",
        entry: "src/entry.less",
        loaded: &[],
    },
    Lookup {
        name: "L4 folder index is not used",
        files: &[
            ("src/entry.less", "@import \"dir\";"),
            ("src/dir/index.less", "@a: 1;"),
        ],
        load_paths: "",
        entry: "src/entry.less",
        loaded: &[],
    },
    Lookup {
        name: "L5 paths option",
        files: &[
            ("src/entry.less", "@import \"vars\";"),
            ("lib/vars.less", "@a: 1;"),
        ],
        load_paths: "'lib'",
        entry: "src/entry.less",
        loaded: &["lib/vars.less"],
    },
    Lookup {
        name: "L6 relative wins over paths",
        files: &[
            ("src/entry.less", "@import \"vars\";"),
            ("src/vars.less", "@a: 1;"),
            ("lib/vars.less", "@a: 2;"),
        ],
        load_paths: "'lib'",
        entry: "src/entry.less",
        loaded: &["src/vars.less"],
    },
    Lookup {
        name: "L8 css extension is plain css",
        files: &[
            ("src/entry.less", "@import \"plain.css\";"),
            ("src/plain.css", ".a{}"),
        ],
        load_paths: "",
        entry: "src/entry.less",
        loaded: &[],
    },
];

#[test]
fn the_lookup_order_matches_the_sass_and_less_compilers() {
    for lookup in LOOKUPS {
        let dialect = if lookup.entry.ends_with(".less") {
            "less: { paths"
        } else {
            "scss: { loadPaths"
        };
        let config = format!(
            "export default {{ css: {{ preprocessorOptions: {{ {dialect}: [{}] }} }} }} }};\n",
            lookup.load_paths
        );
        let mut files: Vec<(&str, &str)> = lookup.files.to_vec();
        if !lookup.load_paths.is_empty() {
            files.push(("vite.config.ts", &config));
        }
        let root = repository(&files);
        let inspected = soll(root.path(), "inspect", &[lookup.entry]);
        let loaded: BTreeSet<String> = inspected["data"]["edges"]
            .as_array()
            .expect("edges")
            .iter()
            .filter(|edge| edge["from"] == lookup.entry)
            .filter_map(|edge| edge["to"].as_str())
            .map(str::to_owned)
            .collect();
        assert_eq!(loaded, set(lookup.loaded), "{}", lookup.name);
    }
}

const OPT_OUT: (&str, &str) = (
    "soll.toml",
    "[plugins]\nvitest = false\n\n[resolve]\nfile-relative = false\n",
);

fn opt_out_repository(importer: &str, rule: &str) -> TempDir {
    repository(&[
        OPT_OUT,
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"theme":["tokens/theme.ts"]}}}"#,
        ),
        ("tokens/theme.ts", "export const theme = 1;\n"),
        ("src/_theme.scss", "$a: 1;\n"),
        ("src/theme.less", "@a: 1;\n"),
        ("src/m.test.ts", "import 'theme';\n"),
        (importer, rule),
    ])
}

fn opt_out_case(importer: &str, rule: &str, partial: &str) {
    let root = opt_out_repository(importer, rule);
    let token = selected(root.path(), "tokens/theme.ts");
    assert!(
        token.contains("src/m.test.ts") && !token.contains(importer),
        "{importer}: a token edit selects only the script: {token:?}"
    );
    let loaded = selected(root.path(), partial);
    assert!(
        loaded.contains(importer) && !loaded.contains("src/m.test.ts"),
        "{importer}: a partial edit selects only the stylesheet: {loaded:?}"
    );
}

#[test]
fn a_scss_file_before_a_script_shares_no_result_with_both_opt_outs() {
    opt_out_case("src/a.scss", "@use \"theme\";\n", "src/_theme.scss");
}

#[test]
fn a_scss_file_after_a_script_shares_no_result_with_both_opt_outs() {
    opt_out_case("src/z.scss", "@use \"theme\";\n", "src/_theme.scss");
}

#[test]
fn a_less_file_before_a_script_shares_no_result_with_both_opt_outs() {
    opt_out_case("src/a.less", "@import \"theme\";\n", "src/theme.less");
}

#[test]
fn a_less_file_after_a_script_shares_no_result_with_both_opt_outs() {
    opt_out_case("src/z.less", "@import \"theme\";\n", "src/theme.less");
}
