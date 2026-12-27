use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const PACKAGE: (&str, &str) = (
    "package.json",
    r#"{ "name": "stylesheet-forms-fixture", "private": true }"#,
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

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn files_of(value: &Value) -> BTreeSet<String> {
    value["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the data has no files: {value}"))
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .map(str::to_owned)
        .collect()
}

fn selected_by(root: &Path, changed: &str, task: Option<&str>) -> BTreeSet<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    files_of(&soll(root, &args))
}

const TASKS: [Option<&str>; 2] = [Some("test"), None];

fn selects(root: &Path, changed: &str, test: &str, expected: bool, label: &str) {
    for task in TASKS {
        let found = selected_by(root, changed, task);
        assert_eq!(
            found.contains(test),
            expected,
            "{label}: change {changed} with task {task:?} gave {found:?}"
        );
    }
}

fn stylesheet_case(
    label: &str,
    entry: &str,
    source: &str,
    files: &[(&str, &str)],
    loaded: &[&str],
) {
    let root = fixture(entry, source, files);
    for path in loaded {
        selects(root.path(), path, "src/t.test.ts", true, label);
    }
}

fn fixture(entry: &str, source: &str, files: &[(&str, &str)]) -> TempDir {
    let test_import = format!("import './{}';\n", entry.trim_start_matches("src/"));
    let mut all: Vec<(&str, &str)> = vec![(entry, source), ("src/t.test.ts", &test_import)];
    all.extend_from_slice(files);
    repository(&all)
}

fn no_edge_case(label: &str, entry: &str, source: &str, files: &[(&str, &str)], absent: &[&str]) {
    let root = fixture(entry, source, files);
    for path in absent {
        selects(root.path(), path, "src/t.test.ts", false, label);
    }
}

const MIXINS: (&str, &str) = ("src/_mixins.scss", "$m: 1;\n");
const VARIABLES: (&str, &str) = ("src/_variables.scss", "$v: 1;\n");

#[test]
fn a_comment_in_a_scss_load_list_keeps_each_edge() {
    let both = ["src/_variables.scss", "src/_mixins.scss"];
    stylesheet_case(
        "line comment in a list",
        "src/entry.scss",
        "@import 'variables', // colors\n'mixins';\n",
        &[VARIABLES, MIXINS],
        &both,
    );
    stylesheet_case(
        "block comment in a list",
        "src/entry.scss",
        "@import 'variables', /* c */ 'mixins';\n",
        &[VARIABLES, MIXINS],
        &both,
    );
}

#[test]
fn a_comment_inside_a_scss_use_or_forward_keeps_the_edge() {
    let sources = [
        "@use /* c */ 'mixins';\n",
        "@use // c\n 'mixins';\n",
        "@forward /* c */ 'mixins';\n",
        "@forward 'mixins' /* c */ show $m;\n",
        "@use 'mixins' /* c */ as m;\n",
        "@use 'mixins' as /* c */ m;\n",
        "@use 'mixins' // c\n as m;\n",
        "@use 'mixins' /* c */ with ($a: 1);\n",
    ];
    for source in sources {
        stylesheet_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
}

#[test]
fn a_comment_in_a_less_import_keeps_the_edge() {
    let vars = ("src/vars.less", "@a: 1;\n");
    for source in [
        "@import // c\n'vars';\n",
        "@import /* c */ 'vars';\n",
        "@import (reference) /* c */ 'vars';\n",
    ] {
        stylesheet_case(
            source,
            "src/entry.less",
            source,
            &[vars],
            &["src/vars.less"],
        );
    }
}

#[test]
fn meta_load_css_with_a_literal_argument_has_an_edge() {
    let sources = [
        "@use 'sass:meta';\n.a { @include meta.load-css('mixins'); }\n",
        "@use 'sass:meta';\n.a { @include meta.load-css(\"mixins\", $with: (a: 1)); }\n",
        "@use 'sass:meta' as m;\n.a { @include m.load-css('mixins'); }\n",
        "@use 'sass:meta' as *;\n.a { @include load-css('mixins'); }\n",
        "@use 'sass:meta';\n.a { @include meta.load-css(/* c */ 'mixins' /* c */, $with: (a: 1)); }\n",
    ];
    for source in sources {
        stylesheet_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
}

#[test]
fn meta_load_css_with_a_computed_argument_has_no_edge() {
    let sources = [
        "@use 'sass:meta';\n$name: 'mixins';\n.a { @include meta.load-css($name); }\n",
        "@use 'sass:meta';\n$x: 'mixins';\n.a { @include meta.load-css('mix' + 'ins'); }\n",
    ];
    for source in sources {
        no_edge_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
}

#[test]
fn an_import_reaches_the_import_only_file_beside_the_plain_file() {
    for (import_only, plain) in [
        ("src/_theme.import.scss", "src/_theme.scss"),
        ("src/theme.import.scss", "src/_theme.scss"),
        ("src/_theme.import.scss", "src/theme.scss"),
    ] {
        let files = [(import_only, "$a: 1;\n"), (plain, "$b: 2;\n")];
        stylesheet_case(
            import_only,
            "src/entry.scss",
            "@import 'theme';\n",
            &files,
            &[import_only, plain],
        );
    }
}

#[test]
fn an_import_reaches_an_import_only_file_without_a_plain_file() {
    let files = [("src/_theme.import.scss", "$a: 1;\n")];
    stylesheet_case(
        "only the import-only file",
        "src/entry.scss",
        "@import 'theme';\n",
        &files,
        &["src/_theme.import.scss"],
    );
    let folder = [("src/dir/_index.import.scss", "$a: 1;\n")];
    stylesheet_case(
        "folder index",
        "src/entry.scss",
        "@import 'dir';\n",
        &folder,
        &["src/dir/_index.import.scss"],
    );
    stylesheet_case(
        "explicit extension",
        "src/entry.scss",
        "@import 'theme.scss';\n",
        &[
            ("src/_theme.import.scss", "$a: 1;\n"),
            ("src/_theme.scss", "$b: 2;\n"),
        ],
        &["src/_theme.import.scss", "src/_theme.scss"],
    );
}

#[test]
fn a_use_or_forward_does_not_reach_the_import_only_file() {
    for rule in ["@use 'theme';\n", "@forward 'theme';\n"] {
        no_edge_case(
            rule,
            "src/entry.scss",
            rule,
            &[
                ("src/_theme.import.scss", "$a: 1;\n"),
                ("src/_theme.scss", "$b: 2;\n"),
            ],
            &["src/_theme.import.scss"],
        );
        stylesheet_case(
            rule,
            "src/entry.scss",
            rule,
            &[
                ("src/_theme.import.scss", "$a: 1;\n"),
                ("src/_theme.scss", "$b: 2;\n"),
            ],
            &["src/_theme.scss"],
        );
    }
}

#[test]
fn the_edge_of_main_to_a_partial_stays_next_to_the_import_only_edge() {
    let root = repository(&[
        ("src/direct.test.ts", "import './_theme.scss';\n"),
        ("src/t.test.ts", "import './entry.scss';\n"),
        ("src/entry.scss", "@import 'theme';\n"),
        ("src/_theme.scss", "$b: 2;\n"),
        ("src/_theme.import.scss", "$a: 1;\n"),
    ]);
    let inspected = soll(root.path(), &["inspect", "src/direct.test.ts"]);
    let edges = inspected["data"]["edges"].to_string();
    assert!(
        edges.contains("\"rawSpecifier\":\"./_theme.scss\""),
        "{edges}"
    );
    selects(
        root.path(),
        "src/_theme.scss",
        "src/direct.test.ts",
        true,
        "edge of main",
    );
    selects(
        root.path(),
        "src/_theme.scss",
        "src/t.test.ts",
        true,
        "plain edge",
    );
    selects(
        root.path(),
        "src/_theme.import.scss",
        "src/t.test.ts",
        true,
        "import-only edge",
    );
    selects(
        root.path(),
        "src/_theme.import.scss",
        "src/direct.test.ts",
        false,
        "no cross edge",
    );
}

#[test]
fn a_less_url_or_inline_import_has_an_edge() {
    let cases: [(&str, &str, &str); 5] = [
        ("@import url(vars.less);\n", "src/vars.less", "@a: 1;\n"),
        ("@import url(\"vars.less\");\n", "src/vars.less", "@a: 1;\n"),
        (
            "@import (inline) 'inl.css';\n",
            "src/inl.css",
            ".i { x: 1 }\n",
        ),
        ("@import (inline) 'inl.less';\n", "src/inl.less", "@a: 1;\n"),
        ("@import (less) url(m.css);\n", "src/m.css", ".m { x: 1 }\n"),
    ];
    for (source, file, content) in cases {
        stylesheet_case(
            source,
            "src/entry.less",
            source,
            &[(file, content)],
            &[file],
        );
    }
}

#[test]
fn the_other_less_options_read_the_file_where_the_compiler_reads_it() {
    for option in [
        "reference",
        "less",
        "once",
        "multiple",
        "optional",
        "reference, optional",
    ] {
        let source = format!("@import ({option}) 'm';\n");
        stylesheet_case(
            &source,
            "src/entry.less",
            &source,
            &[("src/m.less", "@a: 1;\n")],
            &["src/m.less"],
        );
        let source = format!("@import ({option}) 'm.less';\n");
        stylesheet_case(
            &source,
            "src/entry.less",
            &source,
            &[("src/m.less", "@a: 1;\n")],
            &["src/m.less"],
        );
    }
    for option in ["css", "css, optional"] {
        let source = format!("@import ({option}) 'm.less';\n");
        no_edge_case(
            &source,
            "src/entry.less",
            &source,
            &[("src/m.less", "@a: 1;\n")],
            &["src/m.less"],
        );
    }
    for option in ["reference", "once", "multiple", "optional"] {
        let source = format!("@import ({option}) 'm.css';\n");
        no_edge_case(
            &source,
            "src/entry.less",
            &source,
            &[("src/m.css", ".m{x:1}\n")],
            &["src/m.css"],
        );
    }
}

#[test]
fn an_unquoted_url_with_slashes_does_not_hide_the_next_import() {
    let sources = [
        ".a{b:url(http://x.invalid/y.png)} @import 'mixins';\n",
        "@import url(foo), 'mixins';\n",
        "@import url(data:image/png;base64,AAAA//BBBB), 'mixins';\n",
        ".a{b:url(data:image/png;base64,AA//BB)} @import 'mixins';\n",
        ".a{b:url(a\\)b//c)} @import 'mixins';\n",
        ".a{b:url(#{$x}//y)} @import 'mixins';\n",
        "@import url(#{$x}), 'mixins';\n",
        ".a{b:URL( http://x.invalid/y.png )}\n@import 'mixins';\n",
    ];
    for source in sources {
        stylesheet_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
    let less_source = ".a{b:url(http://x.invalid/y.png)} @import 'mixins';\n";
    stylesheet_case(
        less_source,
        "src/entry.less",
        less_source,
        &[("src/mixins.less", "@a: 1;\n")],
        &["src/mixins.less"],
    );
}

#[test]
fn a_plain_css_import_of_sass_has_no_sass_edge() {
    let sources = [
        "@import url('theme');\n",
        "@import url(theme);\n",
        "@import 'theme' screen;\n",
        "@import 'theme' screen and (min-width: 1px);\n",
        "@import 'theme' supports(display: grid);\n",
        "@import 'theme.css';\n",
        "@import 'http://x.invalid/theme';\n",
        "@import '//x.invalid/theme';\n",
    ];
    for source in sources {
        no_edge_case(
            source,
            "src/entry.scss",
            source,
            &[
                ("src/_theme.scss", "$b: 2;\n"),
                ("src/theme.css", ".t{x:1}\n"),
            ],
            &["src/_theme.scss"],
        );
    }
}

#[test]
fn a_less_import_with_a_media_query_keeps_the_edge() {
    let source = "@import 'vars' screen;\n";
    stylesheet_case(
        source,
        "src/entry.less",
        source,
        &[("src/vars.less", "@a: 1;\n")],
        &["src/vars.less"],
    );
}

#[test]
fn a_config_that_soll_cannot_read_gives_one_warning_with_its_file() {
    let root = repository(&[
        (
            "vitest.unit.config.ts",
            "export default { css: { preprocessorOptions: { scss: { loadPaths: ['styles'] } } } };\n",
        ),
        ("src/menu.test.ts", "import './menu.scss';\n"),
        ("src/menu.scss", "@use \"colors\";\n"),
        ("styles/_colors.scss", "$c: red;\n"),
    ]);
    for task in TASKS {
        let mut args = vec!["affected", "--changed", "styles/_colors.scss"];
        if let Some(task) = task {
            args.extend(["--task", task]);
        }
        let envelope = soll(root.path(), &args);
        let warnings = envelope["errors"].to_string();
        assert_eq!(
            warnings.matches("vitest.unit.config.ts").count(),
            1,
            "{task:?}: {envelope}"
        );
    }
}

#[test]
fn a_css_option_from_another_file_gives_a_warning() {
    let root = repository(&[
        (
            "vite.config.ts",
            "import { shared } from './shared';\nexport default { css: shared };\n",
        ),
        ("shared.ts", "export const shared = {};\n"),
        ("src/menu.test.ts", "import './menu.scss';\n"),
        ("src/menu.scss", "@use \"colors\";\n"),
        ("styles/_colors.scss", "$c: red;\n"),
    ]);
    let envelope = soll(
        root.path(),
        &["affected", "--changed", "styles/_colors.scss"],
    );
    let warnings = envelope["errors"].to_string();
    assert_eq!(warnings.matches("vite.config.ts").count(), 1, "{envelope}");
}

#[test]
fn meta_load_css_with_a_url_label_or_an_underscore_has_an_edge() {
    let sources = [
        "@use 'sass:meta';\n.a { @include meta.load-css($url: \"mixins\"); }\n",
        "@use 'sass:meta';\n.a { @include meta.load_css(\"mixins\"); }\n",
        "@use 'sass:meta';\n.a { @include meta.load_css($url: 'mixins', $with: (a: 1)); }\n",
        "@use 'sass:meta' as m;\n.a { @include m.load-css( $url /* c */ : /* c */ 'mixins'); }\n",
        "@use 'sass:meta' as *;\n.a { @include load_css($url: 'mixins'); }\n",
    ];
    for source in sources {
        stylesheet_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
}

#[test]
fn meta_load_css_with_another_label_or_a_computed_url_has_no_edge() {
    let sources = [
        "@use 'sass:meta';\n.a { @include meta.load-css($other: 'mixins'); }\n",
        "@use 'sass:meta';\n$name: 'mixins';\n.a { @include meta.load-css($url: $name); }\n",
        "@use 'sass:meta';\n.a { @include meta.load-css($url: 'mix' + 'ins'); }\n",
    ];
    for source in sources {
        no_edge_case(
            source,
            "src/entry.scss",
            source,
            &[MIXINS],
            &["src/_mixins.scss"],
        );
    }
}

#[test]
fn meta_load_css_keeps_the_edge_of_main_through_another_reducer() {
    let root = repository(&[
        (
            "src/entry.scss",
            "@use 'sass:meta';\n@use 'mixins';\n.a { @include meta.load_css($url: 'other'); }\n",
        ),
        ("src/mixins.scss", "$m: 1;\n"),
        ("src/_other.scss", "$o: 1;\n"),
    ]);
    let inspected = soll(root.path(), &["inspect", "src/entry.scss"]);
    let mut edges: Vec<(String, String)> = inspected["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| edge["from"] == "src/entry.scss")
        .map(|edge| {
            (
                edge["to"].as_str().expect("to").to_owned(),
                edge["rawSpecifier"].as_str().expect("raw").to_owned(),
            )
        })
        .collect();
    edges.sort();
    assert_eq!(
        edges,
        [
            ("src/_other.scss".to_owned(), "other".to_owned()),
            ("src/mixins.scss".to_owned(), "mixins".to_owned()),
        ]
    );
}

fn warnings_of(files: &[(&str, &str)], changed: &str) -> Vec<(Option<&'static str>, String)> {
    let root = repository(files);
    TASKS
        .iter()
        .map(|task| {
            let mut args = vec!["affected", "--changed", changed];
            if let Some(task) = task {
                args.extend(["--task", task]);
            }
            (*task, soll(root.path(), &args)["errors"].to_string())
        })
        .collect()
}

const STYLE_FILES: [(&str, &str); 3] = [
    ("src/menu.test.ts", "import './menu.scss';\n"),
    ("src/menu.scss", "@use \"colors\";\n"),
    ("styles/_colors.scss", "$c: red;\n"),
];

fn config_case(config: (&str, &str)) -> Vec<(Option<&'static str>, String)> {
    let mut files = vec![config];
    files.extend(STYLE_FILES);
    warnings_of(&files, "styles/_colors.scss")
}

#[test]
fn a_config_without_options_in_code_gives_no_warning() {
    let configs = [
        (
            "vite.config.ts",
            "import { entry, loader } from './parts';\nexport default { build: { lib: { entry: { css: entry } } }, esbuild: { loader: { css: loader } } };\n",
        ),
        (
            "vite.config.ts",
            "export default { build: { lib: { entry: { css: path.resolve('a') } } } };\n",
        ),
        (
            "vitest.unit.config.ts",
            "// the preprocessorOptions of the app are in another place\nexport default {};\n",
        ),
        (
            "vitest.unit.config.ts",
            "/* preprocessorOptions */\nexport default { name: 'other' };\n",
        ),
    ];
    for config in configs {
        for (task, warnings) in config_case(config) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{config:?} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_workspace_file_or_a_unit_config_with_options_gives_one_warning() {
    let options =
        "export default [{ css: { preprocessorOptions: { scss: { loadPaths: ['styles'] } } } }];\n";
    for name in [
        "vitest.workspace.ts",
        "vitest.workspace.mts",
        "config/unit.config.ts",
    ] {
        for (task, warnings) in config_case((name, options)) {
            assert_eq!(
                warnings.matches(name).count(),
                1,
                "{name} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_css_option_below_a_mode_key_named_build_gives_a_warning() {
    let configs = [
        (
            "vite.config.ts",
            "import shared from './shared';\nconst byMode = { build: { css: shared.css }, serve: {} };\nexport default ({ command }) => byMode[command];\n",
        ),
        (
            "vite.config.ts",
            "import shared from './shared';\nexport default { environments: { esbuild: { css: shared.css } } };\n",
        ),
        (
            "vite.config.ts",
            "import shared from './shared';\nexport default { build: { css: shared.css } };\n",
        ),
    ];
    for config in configs {
        let mut files = vec![config, ("shared.ts", "export default { css: {} };\n")];
        files.extend(STYLE_FILES);
        for (task, warnings) in warnings_of(&files, "styles/_colors.scss") {
            assert_eq!(
                warnings.matches("vite.config.ts").count(),
                1,
                "{config:?} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn an_assignment_to_the_preprocessor_options_gives_a_warning() {
    let configs = [
        (
            "vitest.unit.config.ts",
            "const c: any = { css: {} };\nc.css.preprocessorOptions = { scss: { loadPaths: ['styles'] } };\nexport default c;\n",
        ),
        (
            "vitest.unit.config.ts",
            "const c: any = { css: {} };\nc.css['preprocessorOptions'] = { scss: { loadPaths: ['styles'] } };\nexport default c;\n",
        ),
        (
            "config/unit.config.ts",
            "const c: any = { css: {} };\nc.css.preprocessorOptions = { scss: { loadPaths: ['styles'] } };\nexport default c;\n",
        ),
    ];
    for config in configs {
        for (task, warnings) in config_case(config) {
            assert_eq!(
                warnings.matches(config.0).count(),
                1,
                "{config:?} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_literal_value_of_a_preprocessor_options_property_gives_no_warning() {
    for value in ["true", "false", "1", "null"] {
        let source = format!("export const appConfig = {{ preprocessorOptions: {value} }};\n");
        for (task, warnings) in config_case(("src/app.config.ts", &source)) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{value} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_member_access_of_the_preprocessor_options_in_a_vite_named_config_gives_a_warning() {
    let configs = [
        "const c: any = { css: {} };\nc.css.preprocessorOptions.scss = { loadPaths: ['styles'] };\nexport default c;\n",
        "const c: any = { css: {} };\nc.css.preprocessorOptions!.scss.loadPaths = ['styles'];\nexport default c;\n",
        "declare const preprocessorOptions: any;\npreprocessorOptions!.scss.loadPaths = ['styles'];\nexport default {};\n",
        "const c: any = { css: {} };\nObject.assign(c.css.preprocessorOptions, { scss: { loadPaths: ['styles'] } });\nexport default c;\n",
        "const c: any = { css: {} };\nconst po = c.css.preprocessorOptions;\npo.scss = { loadPaths: ['styles'] };\nexport default c;\n",
        "const c: any = { css: {} };\n(c.css.preprocessorOptions as any) = { scss: { loadPaths: ['styles'] } };\nexport default c;\n",
        "declare const shared: any;\nexport default { css: makeCss(shared.preprocessorOptions) };\n",
        "declare const shared: any;\nconst { preprocessorOptions } = shared.css;\nexport default {};\n",
    ];
    let mut misses = Vec::new();
    for name in ["vite.unit.config.ts", "vitest.unit.config.ts"] {
        for source in configs {
            for (task, warnings) in config_case((name, source)) {
                if warnings.matches(name).count() != 1 {
                    misses.push(format!("{name} {task:?} {source}: {warnings}"));
                }
            }
        }
    }
    assert!(misses.is_empty(), "no warning in:\n{}", misses.join("\n"));
}

#[test]
fn a_literal_assignment_to_the_preprocessor_options_in_a_vite_named_config_gives_no_warning() {
    let configs = [
        "const c: any = { css: {} };\nc.css.preprocessorOptions = true;\nexport default c;\n",
        "const c: any = { css: {} };\n(c.css.preprocessorOptions as any) = null;\nexport default c;\n",
    ];
    for source in configs {
        for (task, warnings) in config_case(("vite.unit.config.ts", source)) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{source} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_binding_a_class_property_an_export_or_a_wrapped_key_gives_a_warning() {
    let configs = [
        "export const preprocessorOptions = { scss: { loadPaths: ['styles'] } };\n",
        "class K { preprocessorOptions = v; }\nexport default {};\n",
        "export { preprocessorOptions } from './shared';\n",
        "const c: any = { css: {} };\nc.css[('preprocessorOptions')] = v;\nexport default c;\n",
        "const c: any = { css: {} };\nc.css['preprocessorOptions' as const] = v;\nexport default c;\n",
    ];
    let mut misses = Vec::new();
    for name in ["vite.unit.config.ts", "vitest.unit.config.ts"] {
        for source in configs {
            let mut files = vec![(name, source), ("shared.ts", "export default {};\n")];
            files.extend(STYLE_FILES);
            for (task, warnings) in warnings_of(&files, "styles/_colors.scss") {
                if warnings.matches("cannot read the load paths").count() != 1 {
                    misses.push(format!("{name} {task:?} {source}: {warnings}"));
                }
            }
        }
    }
    assert!(misses.is_empty(), "no warning in:\n{}", misses.join("\n"));
}

#[test]
fn a_literal_class_property_or_wrapped_key_in_a_vite_named_config_gives_no_warning() {
    let configs = [
        "class K { preprocessorOptions = true; }\nexport default {};\n",
        "const c: any = { css: {} };\nc.css[('preprocessorOptions')] = null;\nexport default c;\n",
    ];
    for source in configs {
        for (task, warnings) in config_case(("vite.unit.config.ts", source)) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{source} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_string_with_the_name_gives_a_warning() {
    let configs = [
        "const c: any = { css: {} };\nObject.defineProperty(c.css, 'preprocessorOptions', { value: { scss: { loadPaths: ['styles'] } } });\nexport default c;\n",
        "const c: any = { css: {} };\nReflect.set(c.css, 'preprocessorOptions', { scss: { loadPaths: ['styles'] } });\nexport default c;\n",
        "const c: any = { css: {} };\nconst key = 'preprocessorOptions';\nc.css[key] = { scss: { loadPaths: ['styles'] } };\nexport default c;\n",
        "declare function set(o: any, p: string, v: any): void;\nconst c: any = { css: {} };\nset(c, 'css.preprocessorOptions.scss', { loadPaths: ['styles'] });\nexport default c;\n",
    ];
    let mut misses = Vec::new();
    for name in ["vite.unit.config.ts", "vitest.unit.config.ts"] {
        for source in configs {
            for (task, warnings) in config_case((name, source)) {
                if warnings.matches(name).count() != 1 {
                    misses.push(format!("{name} {task:?} {source}: {warnings}"));
                }
            }
        }
    }
    assert!(misses.is_empty(), "no warning in:\n{}", misses.join("\n"));
}

#[test]
fn a_comment_and_a_literal_target_with_a_string_key_give_no_warning() {
    let configs = [
        "// Object.defineProperty(c.css, 'preprocessorOptions', v)\nexport default {};\n",
        "const c: any = { css: {} };\nc.css['preprocessorOptions'] = true;\nexport default c;\n",
        "export default { 'preprocessorOptions': null };\n",
    ];
    for source in configs {
        for (task, warnings) in config_case(("vite.unit.config.ts", source)) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{source} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_form_that_is_not_proven_safe_gives_a_warning() {
    let configs = [
        "import { preprocessorOptions as po } from './shared';\nexport default { css: po };\n",
        "import { preprocessorOptionsShared } from './shared';\nexport default { css: preprocessorOptionsShared };\n",
        "declare const shared: any;\nexport default { css: shared.preprocessorOptionsForApp };\n",
        "declare const shared: any;\n({ preprocessorOptions: po } = shared);\nexport default { css: po };\n",
        "export * as preprocessorOptions from './shared';\n",
        "class K { static get preprocessorOptions() { return makeOptions(); } }\nexport default {};\n",
        "class K { preprocessorOptions() { return makeOptions(); } }\nexport default {};\n",
        "class K { accessor preprocessorOptions = makeOptions(); }\nexport default {};\n",
        "export default { name: /preprocessorOptions/ };\n",
        "export default { preprocessorOptions: true, ;\n",
    ];
    let mut misses = Vec::new();
    for name in ["vite.unit.config.ts", "vitest.unit.config.ts"] {
        for source in configs {
            let mut files = vec![(name, source), ("shared.ts", "export default {};\n")];
            files.extend(STYLE_FILES);
            for (task, warnings) in warnings_of(&files, "styles/_colors.scss") {
                if warnings.matches("cannot read the load paths").count() != 1 {
                    misses.push(format!("{name} {task:?} {source}: {warnings}"));
                }
            }
        }
    }
    assert!(misses.is_empty(), "no warning in:\n{}", misses.join("\n"));
}

#[test]
fn a_comment_with_a_longer_name_and_an_exact_key_with_a_literal_give_no_warning() {
    let configs = [
        "// preprocessorOptionsShared\nexport default { preprocessorOptions: true };\n",
        "export default { preprocessorOptions: null, 'preprocessorOptions': 1 };\n",
    ];
    for source in configs {
        for (task, warnings) in config_case(("vite.unit.config.ts", source)) {
            assert_eq!(
                warnings.matches("preprocessorOptions").count(),
                0,
                "{source} {task:?}: {warnings}"
            );
        }
    }
}

#[test]
fn a_key_that_only_contains_the_name_gives_a_warning() {
    let configs = [
        "export default unflatten({ \"css.preprocessorOptions.scss.loadPaths.0\": \"./styles\" });\n",
        "export default makeConfig({ preprocessorOptionsScssLoadPath: \"./styles\" });\n",
        "const c: any = {};\nc[\"css.preprocessorOptions.scss.loadPaths\"] = \"./styles\";\nexport default unflatten(c);\n",
        "export default { vitepreprocessorOptionsX: \"x\", css: shared };\n",
        "export default { preprocessorOptions: \"./styles\" };\n",
    ];
    let mut misses = Vec::new();
    for source in configs {
        let mut files = vec![("vite.unit.config.ts", source)];
        files.extend(STYLE_FILES);
        for (task, warnings) in warnings_of(&files, "styles/_colors.scss") {
            if warnings.matches("cannot read the load paths").count() != 1 {
                misses.push(format!("{task:?} {source}: {warnings}"));
            }
        }
    }
    assert!(misses.is_empty(), "no warning in:\n{}", misses.join("\n"));
}
