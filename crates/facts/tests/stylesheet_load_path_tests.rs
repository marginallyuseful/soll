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
    for value in ["true", "'x'", "1", "null", "10n"] {
        assert!(!named(&format!(
            "export const c = {{ preprocessorOptions: {value} }};\n"
        )));
    }
    assert!(named(
        "export const c = { preprocessorOptions: options };\n"
    ));
}

#[test]
fn only_code_names_preprocessor_options() {
    let named = |source: &str| names_preprocessor_options("vite.unit.config.ts", source);
    assert!(!named("// preprocessorOptions\nexport default {};\n"));
    assert!(!named(
        "/* preprocessorOptions */ export default { a: 'preprocessorOptions' };\n"
    ));
    assert!(named(
        "export default { css: { preprocessorOptions: {} } };\n"
    ));
    assert!(named(
        "export default [{ css: { 'preprocessorOptions': shared } }];\n"
    ));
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
        "c.css.preprocessorOptions! = 'x';\n",
        "c.css['preprocessorOptions'] = 1;\n",
    ] {
        assert!(!named(source), "{source}");
    }
}
