use std::time::{Duration, Instant};

use soll_facts::custom::stylesheet_load_paths::{
    names_preprocessor_options, stylesheet_load_paths,
};

fn entries(source: &str) -> Vec<String> {
    stylesheet_load_paths("vite.config.ts", source)
}

#[test]
fn static_load_paths_of_each_form_are_recorded() {
    let source = "import path from 'node:path';\n\
        import { resolve, join } from 'node:path';\n\
        import { fileURLToPath } from 'node:url';\n\
        export default defineConfig({ css: { preprocessorOptions: {\n\
          scss: { loadPaths: ['styles', './more/./shared', path.resolve(__dirname, 'a', 'b'), join(import.meta.dirname, 'c'), fileURLToPath(new URL('./d', import.meta.url))] },\n\
          sass: { includePaths: [`legacy`] },\n\
          less: { paths: ['lessdir'] },\n\
        } } });\n";
    assert_eq!(
        entries(source),
        [
            "scss:styles",
            "scss:more/shared",
            "scss:a/b",
            "scss:c",
            "scss:d",
            "scss:legacy",
            "less:lessdir"
        ]
    );
}

#[test]
fn a_computed_load_path_is_recorded_as_computed() {
    let source = "const dir = compute();\n\
        export default { css: { preprocessorOptions: { scss: { loadPaths: [dir, path.resolve(root, 'x'), ...more] } } } };\n";
    assert_eq!(
        entries(source),
        ["!scss:dir", "!scss:path.resolve(root, 'x')", "!scss:..."]
    );
}

#[test]
fn a_config_without_load_paths_has_no_annotation() {
    assert!(entries("export default { css: { modules: {} } };\n").is_empty());
}

#[test]
fn a_css_key_under_build_or_esbuild_is_no_css_option() {
    let source = "export default { build: { lib: { entry: { css: entry } } },\n\
        esbuild: { loader: { css: loader } } };\n";
    assert!(entries(source).is_empty());
    assert_eq!(
        entries("export default { css: shared };\n"),
        ["!scss:shared"]
    );
}

#[test]
fn a_css_key_below_another_build_or_esbuild_key_is_a_css_option() {
    for source in [
        "const m = { build: { css: shared.css }, serve: {} };\n",
        "export default { build: { css: shared } };\n",
        "export default { environments: { esbuild: { css: shared } } };\n",
        "export default { esbuild: { css: shared } };\n",
        "export default { build: { lib: { css: shared } } };\n",
    ] {
        assert_eq!(entries(source).len(), 1, "{source}");
    }
}

#[test]
fn an_assignment_names_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    assert!(named("c.css.preprocessorOptions = { scss: {} };\n"));
    assert!(named("c.css['preprocessorOptions'] = shared;\n"));
    assert!(!named("c.css.preprocessorOptions = true;\n"));
    assert!(!named("c.css.other = { scss: {} };\n"));
    assert!(!named("// c.css.preprocessorOptions = {};\n"));
}

#[test]
fn a_literal_value_does_not_name_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("app.config.ts", source);
    for value in ["true", "false", "1", "null", "10n"] {
        assert!(!named(&format!(
            "export const c = {{ preprocessorOptions: {value} }};\n"
        )));
    }
    assert!(named("export const c = { preprocessorOptions: 'x' };\n"));
    assert!(named(
        "export const c = { preprocessorOptions: options };\n"
    ));
}

#[test]
fn a_comment_does_not_name_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    assert!(!named("// preprocessorOptions\nexport default {};\n"));
    assert!(!named(
        "/* preprocessorOptions */ export default { a: 1 };\n"
    ));
    assert!(named(
        "export default { css: { preprocessorOptions: {} } };\n"
    ));
    assert!(named(
        "export default [{ css: { 'preprocessorOptions': shared } }];\n"
    ));
}

const STRING_FORMS: [&str; 8] = [
    "Object.defineProperty(c.css, 'preprocessorOptions', { value: v });\n",
    "Reflect.set(c.css, 'preprocessorOptions', v);\n",
    "const key = 'preprocessorOptions';\nc.css[key] = v;\n",
    "set(c, 'css.preprocessorOptions.scss', v);\n",
    "export default { name: 'preprocessorOptions' };\n",
    "Reflect.set(c.css, `preprocessorOptions`, v);\n",
    "const key = `preprocessorOptions`;\nc.css[key] = v;\n",
    "set(c, `css.preprocessorOptions.scss`, v);\n",
];

#[test]
fn a_string_with_the_name_names_preprocessor_options() {
    for path in [
        "vite.unit.config.ts",
        "vitest.unit.config.ts",
        "app.config.ts",
    ] {
        let missed = STRING_FORMS
            .iter()
            .filter(|source| !names_preprocessor_options(path, source))
            .collect::<Vec<_>>();
        assert!(missed.is_empty(), "{path} not named: {missed:?}");
    }
}

#[test]
fn a_literal_target_key_and_a_string_key_of_a_literal_value_do_not_name_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    for source in [
        "c.css['preprocessorOptions'] = 1;\n",
        "c.css[`preprocessorOptions`] = null;\n",
        "export default { 'preprocessorOptions': true };\n",
        "class K { 'preprocessorOptions' = true; }\n",
    ] {
        assert!(!named(source), "{source}");
    }
}

#[test]
fn a_member_access_of_preprocessor_options_in_a_vite_named_config_names_it() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    let missed = [
        "c.css.preprocessorOptions.scss = { loadPaths: ['styles'] };\n",
        "c.css.preprocessorOptions!.scss.loadPaths = ['styles'];\n",
        "preprocessorOptions!.scss.loadPaths = ['styles'];\n",
        "Object.assign(c.css.preprocessorOptions, { scss: {} });\n",
        "const po = c.css.preprocessorOptions;\npo.scss = {};\n",
        "(c.css.preprocessorOptions as any) = { scss: {} };\n",
        "export default { css: makeCss(shared.preprocessorOptions) };\n",
        "export default { css: makeCss(shared['preprocessorOptions']) };\n",
        "const po = c.css?.preprocessorOptions;\n",
        "const { preprocessorOptions } = shared.css;\n",
        "const { preprocessorOptions: po } = shared.css;\n",
    ]
    .into_iter()
    .filter(|source| !named(source))
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "not named: {missed:?}");
}

#[test]
fn a_literal_assignment_through_a_wrapper_does_not_name_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    for source in [
        "c.css.preprocessorOptions = true;\n",
        "(c.css.preprocessorOptions as any) = null;\n",
        "c.css.preprocessorOptions! = 2;\n",
        "c.css['preprocessorOptions'] = 1;\n",
    ] {
        assert!(!named(source), "{source}");
    }
}

#[test]
fn a_binding_a_class_property_an_export_or_a_wrapped_key_names_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    let missed = [
        "export const preprocessorOptions = { scss: { loadPaths: ['styles'] } };\n",
        "class K { preprocessorOptions = v; }\n",
        "export { preprocessorOptions } from './shared';\n",
        "export { shared as preprocessorOptions } from './shared';\n",
        "c.css[('preprocessorOptions')] = v;\n",
        "c.css['preprocessorOptions' as const] = v;\n",
        "c.css[('preprocessorOptions' as const)!] = v;\n",
        "const po = c.css[('preprocessorOptions')];\n",
    ]
    .into_iter()
    .filter(|source| !named(source))
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "not named: {missed:?}");
}

#[test]
fn a_literal_value_of_a_class_property_or_a_wrapped_key_does_not_name_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    for source in [
        "class K { preprocessorOptions = true; }\n",
        "c.css[('preprocessorOptions')] = 1;\n",
        "c.css['preprocessorOptions' as const] = null;\n",
        "c.css[('other')] = v;\n",
        "export { other } from './shared';\n",
        "const other = 1;\n",
    ] {
        assert!(!named(source), "{source}");
    }
}

fn best_time_of(count: usize) -> Duration {
    let source = format!(
        "const c: any = {{}};\n{}export default c;\n",
        "c.preprocessorOptions = 1;\n".repeat(count)
    );
    (0..3)
        .map(|_| {
            let start = Instant::now();
            assert!(!names_preprocessor_options("vite.unit.config.ts", &source));
            start.elapsed()
        })
        .min()
        .expect("three runs")
}

#[test]
fn the_time_of_the_literal_assignments_grows_linearly() {
    let small = best_time_of(5_000);
    let large = best_time_of(20_000);
    assert!(
        large < small * 10 + Duration::from_millis(20),
        "5000 assignments {small:?}, 20000 assignments {large:?}"
    );
}

const UNPROVEN_FORMS: [&str; 12] = [
    "import { preprocessorOptions as po } from './shared';\nexport default { css: po };\n",
    "import { preprocessorOptionsShared } from './shared';\nexport default { css: preprocessorOptionsShared };\n",
    "export default { css: shared.preprocessorOptionsForApp };\n",
    "({ preprocessorOptions: po } = shared);\nexport default { css: po };\n",
    "export * as preprocessorOptions from './shared';\n",
    "class K { static get preprocessorOptions() { return makeOptions(); } }\nexport default {};\n",
    "class K { preprocessorOptions() { return makeOptions(); } }\nexport default {};\n",
    "class K { accessor preprocessorOptions = makeOptions(); }\nexport default {};\n",
    "export default { name: /preprocessorOptions/ };\n",
    "export default { preprocessorOptions: true, ;\n",
    "export default { preprocessorOptions: true };\nconst other = preprocessorOptionsX;\n",
    "export default { 'preprocessorOptions': true, ...{ preprocessorOptions: shared } };\n",
];

#[test]
fn a_form_that_is_not_proven_safe_names_preprocessor_options() {
    for path in ["vite.unit.config.ts", "app.config.ts"] {
        let missed = UNPROVEN_FORMS
            .iter()
            .filter(|source| !names_preprocessor_options(path, source))
            .collect::<Vec<_>>();
        assert!(missed.is_empty(), "{path} not named: {missed:?}");
    }
}

#[test]
fn a_jsx_text_with_the_name_in_a_js_config_names_preprocessor_options() {
    let source = "export default { view: <div>preprocessorOptions</div> };\n";
    assert!(names_preprocessor_options("vite.unit.config.js", source));
}

#[test]
fn a_file_over_the_parse_limit_names_preprocessor_options() {
    let padding = "// ".to_owned() + &"x".repeat(2 * 1024 * 1024) + "\n";
    let source = format!("{padding}export default {{ preprocessorOptions: true }};\n");
    assert!(names_preprocessor_options("vite.unit.config.ts", &source));
}

#[test]
fn only_a_comment_and_a_key_of_a_literal_value_are_proven_safe() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    for source in [
        "// preprocessorOptions\nexport default { preprocessorOptions: true };\n",
        "/* preprocessorOptionsShared */ export default { preprocessorOptions: 1 };\n",
        "class K { static preprocessorOptions = null; }\nexport default {};\n",
        "c.css.preprocessorOptions = false;\n",
    ] {
        assert!(!named(source), "{source}");
    }
    assert!(named(
        "export default { preprocessorOptions: 'preprocessorOptions' };\n"
    ));
    assert!(named(
        "// c\nexport default { [`preprocessorOptions`]: true };\n"
    ));
}

const CONTAINING_FORMS: [&str; 4] = [
    "export default unflatten({ \"css.preprocessorOptions.scss.loadPaths.0\": \"./styles\" });\n",
    "export default makeConfig({ preprocessorOptionsScssLoadPath: \"./styles\" });\n",
    "const c: any = {};\nc[\"css.preprocessorOptions.scss.loadPaths\"] = \"./styles\";\nexport default unflatten(c);\n",
    "export default { vitepreprocessorOptionsX: \"x\", css: shared };\n",
];

#[test]
fn a_key_that_only_contains_the_name_names_preprocessor_options() {
    for path in ["vite.unit.config.ts", "vitest.unit.config.ts"] {
        let missed = CONTAINING_FORMS
            .iter()
            .filter(|source| !names_preprocessor_options(path, source))
            .collect::<Vec<_>>();
        assert!(missed.is_empty(), "{path} not named: {missed:?}");
    }
}

#[test]
fn only_the_exact_key_with_a_value_that_is_no_string_is_proven_safe() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    for source in [
        "export default { preprocessorOptions: false };\n",
        "export default { 'preprocessorOptions': null };\n",
        "export default { preprocessorOptions: 1 };\n",
        "class K { static preprocessorOptions = 10n; }\nexport default {};\n",
        "c.css.preprocessorOptions = true;\n",
        "c.css['preprocessorOptions'] = 1;\n",
    ] {
        assert!(!named(source), "{source}");
    }
    for source in [
        "export default { preprocessorOptions: './styles' };\n",
        "export default { preprocessorOptions: 'x' };\n",
        "c.css.preprocessorOptions = './styles';\n",
        "c.css.preprocessorOptionsX = true;\n",
        "c.css['preprocessorOptions.scss'] = 1;\n",
        "export default { preprocessorOptionsX: false };\n",
    ] {
        assert!(named(source), "{source}");
    }
}
