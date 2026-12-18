use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, ModuleSpecifier, RootRelativePath};
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector};
use soll_facts::custom::vitest_mock::{
    FactoryDoMock, VitestMockCollector, VitestMockSites, VITEST_MOCK_SITES,
};
use soll_parser::types::ImportRecord;

fn static_import(interner: &mut Interner, path: &str, is_type_only: bool) -> ImportRecord {
    ImportRecord {
        specifier: ModuleSpecifier::new(interner.intern(path)),
        names: vec![],
        default: None,
        namespace: None,
        is_type_only,
        is_side_effect: false,
        is_dynamic: false,
        span: soll_core::Span { start: 0, end: 0 },
    }
}

fn sites_with_imports(source: &str, imports: &[(&str, bool)]) -> Option<VitestMockSites> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    assert!(
        parsed.errors.is_empty(),
        "the fixture parses: {:?}",
        parsed.errors
    );
    let mut interner = Interner::new();
    let imports: Vec<ImportRecord> = imports
        .iter()
        .map(|(path, is_type_only)| static_import(&mut interner, path, *is_type_only))
        .collect();
    let path = RootRelativePath::from_forward_slash("src/app.test.tsx");
    let ctx = CollectorContext {
        ast: AstContext::TypeScript {
            program: &parsed.program,
            is_tsx: true,
        },
        source,
        path: &path,
        file_id: FileId::new(InternId(0)),
        imports: &imports,
    };
    let mut diagnostics = DiagnosticBag::new();
    VitestMockCollector::new()
        .collect(&ctx, &mut interner, &mut diagnostics)
        .annotations
        .get(&VITEST_MOCK_SITES)
}

fn sites(source: &str) -> VitestMockSites {
    sites_with_imports(source, &[]).unwrap_or_else(|| panic!("the file has mock sites: {source}"))
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

macro_rules! vitest_mock_sites_factory_mock {
    ($($name:ident: $source:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let sites = sites($source);
                assert_eq!(sites.factory_mocks, ["./x"], "source: {}", $source);
                assert!(sites.loads_original.is_empty(), "sites: {sites:?}");
            }
        )*
    };
}

vitest_mock_sites_factory_mock! {
    vitest_mock_sites_arrow_factory: r#"vi.mock("./x", () => ({ load: vi.fn() }));"#,
    vitest_mock_sites_async_arrow_factory: r#"vi.mock("./x", async () => ({ load: vi.fn() }));"#,
    vitest_mock_sites_function_factory: r#"vi.mock("./x", function () { return {}; });"#,
    vitest_mock_sites_template_literal_path: "vi.mock(`./x`, () => ({}));",
}

macro_rules! vitest_mock_sites_keeps_original {
    ($($name:ident: $source:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let sites = sites_with_imports($source, &[]).unwrap_or_default();
                assert!(sites.factory_mocks.is_empty(), "sites: {sites:?}");
                assert!(sites.factory_do_mocks.is_empty(), "sites: {sites:?}");
            }
        )*
    };
}

vitest_mock_sites_keeps_original! {
    vitest_mock_sites_keeps_automock: r#"vi.mock("./x");"#,
    vitest_mock_sites_keeps_import_original_parameter:
        r#"vi.mock("./x", async (importOriginal) => ({ ...(await importOriginal()) }));"#,
    vitest_mock_sites_keeps_rest_parameter: r#"vi.mock("./x", (...args) => ({ args }));"#,
    vitest_mock_sites_keeps_function_with_parameter:
        r#"vi.mock("./x", function (importOriginal) { return importOriginal(); });"#,
    vitest_mock_sites_keeps_import_actual_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await vi.importActual("./x")) }));"#,
    vitest_mock_sites_keeps_import_mock_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await vi.importMock("./x")) }));"#,
    vitest_mock_sites_keeps_import_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await import("./x")) }));"#,
    vitest_mock_sites_keeps_non_literal_import_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await import(target)) }));"#,
    vitest_mock_sites_keeps_non_literal_import_actual_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await vi.importActual(target)) }));"#,
    vitest_mock_sites_keeps_nested_import_actual_in_factory:
        r#"vi.mock("./x", () => ({ load: async () => (await vi.importActual("./x")).load() }));"#,
    vitest_mock_sites_keeps_import_expression_path:
        r#"vi.mock(import("./x"), () => ({ load: vi.fn() }));"#,
    vitest_mock_sites_keeps_options_object: r#"vi.mock("./x", { spy: true });"#,
    vitest_mock_sites_keeps_factory_reference: r#"vi.mock("./x", factory);"#,
    vitest_mock_sites_keeps_mock_in_test_callback:
        r#"it("a", () => { vi.mock("./x", () => ({})); });"#,
    vitest_mock_sites_keeps_mock_in_condition:
        r#"if (flag) { vi.mock("./x", () => ({})); }"#,
    vitest_mock_sites_keeps_non_literal_path: r#"vi.mock(target, () => ({}));"#,
}

macro_rules! vitest_mock_sites_file_level_original {
    ($($name:ident: $source:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let sites = sites(concat!(r#"vi.mock("./x", () => ({}));"#, "\n", $source));
                assert_eq!(sites.factory_mocks, ["./x"]);
                assert_eq!(sites.loads_original, ["./x"], "source: {}", $source);
            }
        )*
    };
}

vitest_mock_sites_file_level_original! {
    vitest_mock_sites_file_unmock: r#"vi.unmock("./x");"#,
    vitest_mock_sites_file_do_unmock: r#"it("a", () => { vi.doUnmock("./x"); });"#,
    vitest_mock_sites_file_import_actual:
        r#"it("a", async () => { await vi.importActual("./x"); });"#,
    vitest_mock_sites_file_import_mock: r#"const mocked = await vi.importMock("./x");"#,
    vitest_mock_sites_file_second_automock: r#"vi.mock("./x");"#,
}

#[test]
fn vitest_mock_sites_file_without_mock_has_no_annotation() {
    assert_eq!(
        sites_with_imports(r#"const actual = await vi.importActual("./x");"#, &[]),
        None
    );
    assert_eq!(
        sites_with_imports(r#"const x = await import("./x");"#, &[]),
        None
    );
}

#[test]
fn vitest_mock_sites_automock_is_recorded_for_mock_and_do_mock() {
    let sites = sites(r#"vi.mock("./x"); it("a", () => { vi.doMock("./y"); });"#);

    assert_eq!(sites.automocks, ["./x", "./y"]);
    assert_eq!(sites.loads_original, ["./x", "./y"]);
}

#[test]
fn vitest_mock_sites_other_import_actual_in_factory_loads_that_module() {
    let sites = sites(r#"vi.mock("./x", async () => ({ ...(await vi.importActual("./y")) }));"#);

    assert_eq!(sites.factory_mocks, ["./x"]);
    assert_eq!(sites.loads_original, ["./y"]);
}

#[test]
fn vitest_mock_sites_other_import_in_factory_loads_that_module() {
    let sites = sites(r#"vi.mock("./x", async () => ({ ...(await import("./y")) }));"#);

    assert_eq!(sites.factory_mocks, ["./x"]);
    assert_eq!(sites.loads_original, ["./y"]);
    assert_eq!(sites.dynamic_imports, ["./y"]);
}

#[test]
fn vitest_mock_sites_static_imports_exclude_type_only_imports() {
    let sites = sites_with_imports(
        r#"vi.mock("./x", () => ({}));"#,
        &[("./x", false), ("./types", true), ("vitest", false)],
    )
    .expect("the file has mock sites");

    assert_eq!(sites.static_imports, ["./x", "vitest"]);
}

#[test]
fn vitest_mock_sites_do_mock_records_the_imports_before_the_first_call() {
    let sites = sites(
        r#"it("a", async () => {
  await import("./before");
  vi.doMock("./x", () => ({ value: 1 }));
  await import("./x");
  vi.doMock("./x", () => ({ value: 2 }));
  await import("./after");
});"#,
    );

    assert_eq!(
        sites.factory_do_mocks,
        [FactoryDoMock {
            specifier: "./x".to_string(),
            earlier_dynamic_imports: strings(&["./before"]),
        }]
    );
    assert_eq!(sites.dynamic_imports, ["./after", "./before", "./x"]);
    assert!(sites.factory_mocks.is_empty());
}

#[test]
fn vitest_mock_sites_do_mock_with_parameter_keeps_the_original() {
    let sites = sites_with_imports(
        r#"it("a", () => { vi.doMock("./x", (importOriginal) => importOriginal()); });"#,
        &[],
    );

    assert_eq!(sites, None);
}
