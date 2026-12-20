mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::dynamic_require::DynamicRequireCollector;
use soll_facts::custom::react_lazy::ReactLazyCollector;
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector, ImportAction};

fn added_specifiers(source: &str) -> Vec<String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    assert!(
        parsed.errors.is_empty(),
        "the fixture parses: {:?}",
        parsed.errors
    );
    let path = RootRelativePath::from_forward_slash("src/scaffold.tsx");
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
    let collectors: [Box<dyn FactCollector>; 2] = [
        Box::new(DynamicRequireCollector::new()),
        Box::new(ReactLazyCollector::new()),
    ];
    let actions: Vec<_> = collectors
        .iter()
        .flat_map(|collector| {
            collect_for_test(collector.as_ref(), &ctx, &mut interner, &mut diagnostics)
                .import_actions
        })
        .collect();
    let mut specifiers: Vec<String> = actions
        .iter()
        .filter(|(_, action)| matches!(action, ImportAction::Add { .. }))
        .map(|(specifier, _)| interner.resolve(specifier.0).to_string())
        .collect();
    specifiers.sort_unstable();
    specifiers.dedup();
    specifiers
}

macro_rules! specifiers_of {
    ($($name:ident: $source:expr => [$($expected:expr),*],)*) => {
        $(
            #[test]
            fn $name() {
                let expected: Vec<&str> = vec![$($expected),*];
                assert_eq!(added_specifiers($source), expected, "source: {}", $source);
            }
        )*
    };
}

specifiers_of! {
    import_meta_resolve_template_records_the_package:
        "const url = new URL(import.meta.resolve(`ext-pkg/assets${path}`));" => ["ext-pkg"],
    import_meta_resolve_scoped_template_records_the_scoped_package:
        "const url = new URL(import.meta.resolve(`@scope/ext-pkg/assets${path}`));" => ["@scope/ext-pkg"],
    dynamic_import_template_records_the_package:
        "const m = await import(`ext-pkg/sub/${name}.js`);" => ["ext-pkg"],
    dynamic_import_scoped_template_records_the_scoped_package:
        "const m = await import(`@scope/ext-pkg/sub/${name}.js`);" => ["@scope/ext-pkg"],
    require_resolve_template_records_the_package:
        "const p = require.resolve(`ext-pkg/${x}`);" => ["ext-pkg"],
    require_resolve_scoped_template_records_the_scoped_package:
        "const p = require.resolve(`@scope/ext-pkg/${x}`);" => ["@scope/ext-pkg"],
    import_meta_resolve_string_literal_records_its_specifier:
        "const p = import.meta.resolve('ext-pkg/package.json');" => ["ext-pkg/package.json"],
    require_resolve_string_literal_records_its_specifier:
        "const p = require.resolve('ext-pkg/package.json');" => ["ext-pkg/package.json"],
    import_meta_resolve_in_a_class_method_records_the_package:
        "class A { static url(path: string) { return new URL(import.meta.resolve(`ext-pkg/a/${path}`)); } }" => ["ext-pkg"],
    import_meta_resolve_in_a_template_substitution_records_the_package:
        "const s = `${import.meta.resolve(`ext-pkg/a/${path}`)}`;" => ["ext-pkg"],
    template_with_a_relative_prefix_records_nothing:
        "import(`./local/${name}.js`); import.meta.resolve(`../up/${name}`); require.resolve(`./x/${name}`);" => [],
    template_without_a_static_prefix_records_nothing:
        "import(`${base}/x.js`); import.meta.resolve(`${base}/x.js`); require.resolve(`${base}/x.js`);" => [],
    template_with_a_partial_package_name_records_nothing:
        "import(`ext-pkg${suffix}`); import.meta.resolve(`@scope/${name}`); require.resolve(`@scope${name}`);" => [],
    template_with_a_protocol_prefix_records_nothing:
        "import(`node:fs/${name}`); import(`https://host/${name}`); import(`data:${name}`);" => [],
    resolve_call_of_another_object_records_nothing:
        "loader.resolve(`ext-pkg/${x}`); other.meta.resolve(`ext-pkg/${x}`);" => [],
    two_templates_of_different_packages_record_both:
        "import(`ext-pkg/${a}`); import.meta.resolve(`other-pkg/${b}`);" => ["ext-pkg", "other-pkg"],
}
