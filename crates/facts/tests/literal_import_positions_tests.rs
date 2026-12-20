mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::react_lazy::ReactLazyCollector;
use soll_facts::custom::traits::{AstContext, CollectorContext, ImportAction};

fn added_specifiers(source: &str) -> Vec<String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    assert!(
        parsed.errors.is_empty(),
        "the fixture parses: {:?}",
        parsed.errors
    );
    let path = RootRelativePath::from_forward_slash("src/app.tsx");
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
    let output = collect_for_test(
        &ReactLazyCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    let mut specifiers: Vec<String> = output
        .import_actions
        .iter()
        .filter(|(_, action)| matches!(action, ImportAction::Add { .. }))
        .map(|(specifier, _)| interner.resolve(specifier.0).to_string())
        .collect();
    specifiers.sort_unstable();
    specifiers
}

macro_rules! literal_import_position {
    ($($name:ident: $source:expr,)*) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(added_specifiers($source), ["./x"], "source: {}", $source);
            }
        )*
    };
}

literal_import_position! {
    literal_import_position_promise_all_array: r#"await Promise.all([import("./x")]);"#,
    literal_import_position_lazy_callback: r#"const C = lazy(() => import("./x"));"#,
    literal_import_position_destructured_await: r#"const { X } = await import("./x");"#,
    literal_import_position_then_chain: r#"import("./x").then((m) => m.default);"#,
    literal_import_position_then_chain_in_callback:
        r#"const load = () => import("./x").then((m) => ({ default: m.X }));"#,
    literal_import_position_exported_function:
        r#"export function load() { return import("./x"); }"#,
    literal_import_position_exported_async_function:
        r#"export async function load() { const m = await import("./x"); return m; }"#,
    literal_import_position_export_default_function:
        r#"export default function load() { return import("./x"); }"#,
    literal_import_position_export_default_async_function:
        r#"export default async function () { await import("./x"); }"#,
    literal_import_position_class_method:
        r#"class A { load() { return import("./x"); } }"#,
    literal_import_position_exported_class_method:
        r#"export class A { async load() { await import("./x"); } }"#,
    literal_import_position_export_default_class_method:
        r#"export default class { load() { return import("./x"); } }"#,
    literal_import_position_class_property:
        r#"class A { loader = () => import("./x"); }"#,
    literal_import_position_class_static_property:
        r#"class A { static module = import("./x"); }"#,
    literal_import_position_class_static_block:
        r#"class A { static { import("./x"); } }"#,
    literal_import_position_class_getter:
        r#"class A { get module() { return import("./x"); } }"#,
    literal_import_position_class_expression:
        r#"const A = class { load() { return import("./x"); } };"#,
    literal_import_position_object_method:
        r#"const routes = { load() { return import("./x"); } };"#,
    literal_import_position_object_spread:
        r#"const all = { ...(await import("./x")) };"#,
    literal_import_position_computed_member:
        r#"const value = table[(await import("./x")).key];"#,
    literal_import_position_jsx_attribute:
        r#"const view = <Route load={() => import("./x")} />;"#,
    literal_import_position_jsx_child:
        r#"const view = <div>{use(import("./x"))}</div>;"#,
    literal_import_position_template_literal_specifier: "const m = await import(`./x`);",
    literal_import_position_template_literal_expression:
        "const text = `${(await import(\"./x\")).name}`;",
    literal_import_position_tagged_template:
        "const text = tag`${import(\"./x\")}`;",
    literal_import_position_optional_chain:
        r#"registry?.add(import("./x"));"#,
    literal_import_position_yield:
        r#"function* load() { yield import("./x"); }"#,
    literal_import_position_for_init:
        r#"for (let m = await import("./x"); ; ) { break; }"#,
    literal_import_position_for_test:
        r#"for (; await import("./x"); ) { break; }"#,
    literal_import_position_for_update:
        r#"for (let i = 0; i < 1; i++, import("./x")) {}"#,
    literal_import_position_parameter_default:
        r#"function load(module = import("./x")) { return module; }"#,
    literal_import_position_arrow_parameter_default:
        r#"const load = (module = import("./x")) => module;"#,
    literal_import_position_namespace_body:
        r#"namespace N { export const module = import("./x"); }"#,
    literal_import_position_enum_initializer:
        r#"enum E { A = (import("./x"), 1) }"#,
    literal_import_position_variable_in_exported_const_object:
        r#"export const routes = [{ path: "/", component: () => import("./x") }];"#,
    literal_import_position_switch_case:
        r#"switch (kind) { case "a": import("./x"); }"#,
    literal_import_position_catch_block:
        r#"try { run(); } catch { await import("./x"); }"#,
    literal_import_position_decorator_argument:
        r#"@Component({ load: () => import("./x") }) class A {}"#,
    literal_import_position_parenthesized_specifier:
        r#"const m = await import(("./x"));"#,
    literal_import_position_import_options:
        r#"const m = await import("./x", { with: { type: "json" } });"#,
    literal_import_position_assignment_target_default:
        r#"const { module = import("./x") } = options;"#,
    literal_import_position_new_argument:
        r#"const worker = new Loader(import("./x"));"#,
    literal_import_position_labeled_do_while:
        r#"outer: do { await import("./x"); } while (false);"#,
}

#[test]
fn literal_import_non_literal_specifier_gives_no_edge() {
    assert!(added_specifiers("const m = await import(name);").is_empty());
    assert!(added_specifiers("const m = await import(`./locale/${name}`);").is_empty());
    assert!(added_specifiers(r#"const m = await import("./locale/" + name);"#).is_empty());
}

#[test]
fn literal_import_each_specifier_in_one_file_gives_an_edge() {
    let source = r#"
        export class Registry {
            first = () => import("./a");
            second() { return import("./b").then((m) => m.default); }
        }
        export function load(name: string) {
            return Promise.all([import("./c"), import(`./d`), import(name)]);
        }
    "#;
    assert_eq!(added_specifiers(source), ["./a", "./b", "./c", "./d"]);
}
