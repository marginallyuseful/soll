use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector, ImportAction};
use soll_facts::custom::vitest_mock::VitestMockCollector;

fn actions(source: &str) -> (Vec<String>, Vec<String>) {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    assert!(
        parsed.errors.is_empty(),
        "the fixture parses: {:?}",
        parsed.errors
    );
    let path = RootRelativePath::from_forward_slash("src/app.test.tsx");
    let ctx = CollectorContext {
        ast: AstContext::TypeScript {
            program: &parsed.program,
            is_tsx: true,
        },
        source,
        path: &path,
        file_id: FileId::new(InternId(0)),
        imports: &[],
    };
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let output = VitestMockCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (specifier, action) in &output.import_actions {
        let specifier = interner.resolve(specifier.0).to_string();
        match action {
            ImportAction::Add { .. } => added.push(specifier),
            ImportAction::Remove => removed.push(specifier),
        }
    }
    added.sort_unstable();
    removed.sort_unstable();
    (added, removed)
}

macro_rules! vitest_mock_edge {
    ($($name:ident: $source:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let (added, removed) = actions($source);
                assert_eq!(added, ["./x"], "source: {}", $source);
                assert!(removed.is_empty(), "no edge is removed: {removed:?}");
            }
        )*
    };
}

vitest_mock_edge! {
    vitest_mock_edge_mock_automock: r#"vi.mock("./x");"#,
    vitest_mock_edge_mock_with_factory: r#"vi.mock("./x", () => ({ load: vi.fn() }));"#,
    vitest_mock_edge_mock_with_async_factory:
        r#"vi.mock("./x", async (importOriginal) => ({ ...(await importOriginal()) }));"#,
    vitest_mock_edge_mock_with_options: r#"vi.mock("./x", { spy: true });"#,
    vitest_mock_edge_do_mock: r#"vi.doMock("./x", () => ({ load: vi.fn() }));"#,
    vitest_mock_edge_import_actual: r#"const actual = await vi.importActual("./x");"#,
    vitest_mock_edge_import_actual_with_type_argument:
        r#"const actual = await vi.importActual<typeof import("./x")>("./x");"#,
    vitest_mock_edge_import_mock: r#"const mocked = await vi.importMock("./x");"#,
    vitest_mock_edge_unmock: r#"vi.unmock("./x");"#,
    vitest_mock_edge_do_unmock: r#"vi.doUnmock("./x");"#,
    vitest_mock_edge_mock_then_unmock: r#"vi.mock("./x"); vi.unmock("./x");"#,
    vitest_mock_edge_do_mock_then_do_unmock: r#"vi.doMock("./x"); vi.doUnmock("./x");"#,
    vitest_mock_edge_template_literal_path: "vi.mock(`./x`, () => ({}));",
    vitest_mock_edge_import_expression_path:
        r#"vi.mock(import("./x"), () => ({ load: vi.fn() }));"#,
    vitest_mock_edge_import_actual_in_factory:
        r#"vi.mock("./x", async () => ({ ...(await vi.importActual("./x")) }));"#,
    vitest_mock_edge_do_mock_in_test_callback:
        r#"describe("a", () => { it("b", async () => { vi.doMock("./x", () => ({})); }); });"#,
    vitest_mock_edge_mock_in_hook_array:
        r#"const hooks = [() => vi.doMock("./x")];"#,
    vitest_mock_edge_mock_in_object_property:
        r#"const setup = { run: () => vi.doMock("./x") };"#,
    vitest_mock_edge_mock_in_exported_function:
        r#"export function setup() { vi.doMock("./x"); }"#,
    vitest_mock_edge_mock_in_class_method:
        r#"class Harness { setup() { vi.doMock("./x"); } }"#,
    vitest_mock_edge_import_actual_in_then_chain:
        r#"vi.importActual("./x").then((m) => m.default);"#,
    vitest_mock_edge_import_actual_in_promise_all:
        r#"await Promise.all([vi.importActual("./x")]);"#,
    vitest_mock_edge_import_mock_in_jsx:
        r#"const view = <Probe load={() => vi.importMock("./x")} />;"#,
    vitest_mock_edge_mocked_import_actual: r#"vi.mocked(await vi.importActual("./x"));"#,
}

#[test]
fn vitest_mock_edge_each_call_in_one_file_gives_an_edge() {
    let source = r#"
        vi.mock("./a", () => ({ a: 1 }));
        vi.doMock("./b");
        const c = await vi.importActual("./c");
        const d = await vi.importMock("./d");
        vi.unmock("./e");
    "#;
    let (added, removed) = actions(source);
    assert_eq!(added, ["./a", "./b", "./c", "./d", "./e"]);
    assert!(removed.is_empty(), "no edge is removed: {removed:?}");
}

#[test]
fn vitest_mock_edge_import_actual_of_another_module_in_a_factory_gives_both_edges() {
    let (added, removed) =
        actions(r#"vi.mock("./y", async () => ({ ...(await vi.importActual("./x")) }));"#);
    assert_eq!(added, ["./x", "./y"]);
    assert!(removed.is_empty(), "no edge is removed: {removed:?}");
}

#[test]
fn vitest_mock_edge_non_literal_path_gives_no_edge() {
    let (added, removed) = actions("vi.mock(path); vi.importActual(`./${name}`);");
    assert!(added.is_empty());
    assert!(removed.is_empty());
}

#[test]
fn vitest_mock_edge_other_receivers_give_no_edge() {
    let (added, removed) = actions(r#"jest.mock("./x"); other.mock("./x"); vi.fn();"#);
    assert!(added.is_empty());
    assert!(removed.is_empty());
}
