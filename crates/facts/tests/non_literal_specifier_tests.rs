use std::path::Path;

use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;

struct Extraction {
    dynamic_specifiers: Vec<String>,
    unresolved: Vec<String>,
}

fn extract(source: &str) -> Extraction {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/app.test.ts", source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("src/app.test.ts"));
    let registry = FactCollectorRegistry::new().with_defaults();
    let fact = extract_file_fact(
        Path::new("/project/src/app.test.ts"),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("a fact");
    let mut dynamic_specifiers: Vec<String> = fact
        .parsed
        .imports
        .iter()
        .filter(|import| import.is_dynamic)
        .map(|import| interner.resolve(import.specifier.0).to_string())
        .collect();
    dynamic_specifiers.sort_unstable();
    let mut unresolved: Vec<String> = diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::UnresolvedImport)
        .map(|diagnostic| {
            let location = diagnostic.location.expect("a location");
            format!(
                "{}:{}:{} {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                location.line,
                location.column,
                diagnostic.message
            )
        })
        .collect();
    unresolved.sort_unstable();
    Extraction {
        dynamic_specifiers,
        unresolved,
    }
}

#[test]
fn non_literal_specifier_import_call_gives_an_unresolved_import_diagnostic() {
    let extraction = extract("export const load = (name: string) =>\n  import(name);\n");

    assert_eq!(
        extraction.unresolved,
        [
            "src/app.test.ts:2:3 cannot resolve 'import(name)' from 'src/app.test.ts': \
          the specifier is not a string literal"
        ]
    );
    assert!(extraction.dynamic_specifiers.is_empty());
}

#[test]
fn non_literal_specifier_template_with_substitution_gives_a_diagnostic() {
    let extraction = extract("class A { load(name: string) { return import(`./${name}`); } }\n");

    assert_eq!(
        extraction.unresolved,
        [
            "src/app.test.ts:1:39 cannot resolve 'import(`./${name}`)' from 'src/app.test.ts': \
          the specifier is not a string literal"
        ]
    );
}

#[test]
fn non_literal_specifier_vitest_mock_path_gives_a_diagnostic() {
    let extraction = extract("vi.mock(path, () => ({}));\nawait vi.importActual(other);\n");

    assert_eq!(
        extraction.unresolved,
        [
            "src/app.test.ts:1:1 cannot resolve 'vi.mock(path)' from 'src/app.test.ts': \
             the specifier is not a string literal",
            "src/app.test.ts:2:7 cannot resolve 'vi.importActual(other)' from \
             'src/app.test.ts': the specifier is not a string literal",
        ]
    );
}

#[test]
fn non_literal_specifier_vitest_mock_of_an_import_call_gives_one_diagnostic() {
    let extraction = extract("vi.mock(import(name), () => ({}));\nconst other = import(path);\n");

    assert_eq!(
        extraction.unresolved,
        [
            "src/app.test.ts:1:1 cannot resolve 'vi.mock(import(name))' from 'src/app.test.ts': \
             the specifier is not a string literal",
            "src/app.test.ts:2:15 cannot resolve 'import(path)' from 'src/app.test.ts': \
             the specifier is not a string literal",
        ]
    );
}

#[test]
fn non_literal_specifier_vitest_mock_of_an_import_call_gives_one_diagnostic_in_each_form() {
    let long_name = "name".repeat(40);
    for argument in [
        "import( name )".to_string(),
        "(import(name))".to_string(),
        "import(name) as any".to_string(),
        "import(name, { with: { type: \"json\" } })".to_string(),
        "import(\n  name\n)".to_string(),
        format!("import({long_name})"),
    ] {
        let extraction = extract(&format!("vi.mock({argument}, () => ({{}}));\n"));

        assert_eq!(
            extraction.unresolved.len(),
            1,
            "{argument}: {:?}",
            extraction.unresolved
        );
        assert!(
            extraction.unresolved[0].starts_with("src/app.test.ts:1:1 cannot resolve 'vi.mock("),
            "{argument}: {:?}",
            extraction.unresolved
        );
    }
}

#[test]
fn non_literal_specifier_import_call_in_a_later_mock_argument_keeps_its_diagnostic() {
    let extraction = extract("vi.mock(path, () => import(other));\n");

    assert_eq!(
        extraction.unresolved,
        [
            "src/app.test.ts:1:1 cannot resolve 'vi.mock(path)' from 'src/app.test.ts': \
             the specifier is not a string literal",
            "src/app.test.ts:1:21 cannot resolve 'import(other)' from 'src/app.test.ts': \
             the specifier is not a string literal",
        ]
    );
}

#[test]
fn non_literal_specifier_literal_calls_give_no_diagnostic() {
    let extraction = extract(
        "vi.mock(\"./a\", () => ({}));\nconst b = await import(\"./b\");\nconst c = await import(`./c`);\n",
    );

    assert!(
        extraction.unresolved.is_empty(),
        "{:?}",
        extraction.unresolved
    );
    assert_eq!(extraction.dynamic_specifiers, ["./a", "./b", "./c"]);
}

#[test]
fn non_literal_specifier_mocked_module_keeps_its_dynamic_import_edge() {
    let extraction = extract(
        "vi.mock(\"./x\", () => ({ load: vi.fn() }));\nconst { load } = await import(\"./x\");\n",
    );

    assert_eq!(extraction.dynamic_specifiers, ["./x"]);
}

#[test]
fn non_literal_specifier_mocked_module_keeps_its_static_import_edge() {
    let mut fs = MemoryFs::new();
    let source = "import { load } from \"./x\";\nvi.mock(\"./x\");\n";
    fs.add_file("/project/src/app.test.ts", source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("src/app.test.ts"));
    let registry = FactCollectorRegistry::new().with_defaults();
    let fact = extract_file_fact(
        Path::new("/project/src/app.test.ts"),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("a fact");

    assert!(fact
        .parsed
        .imports
        .iter()
        .any(|import| !import.is_dynamic && interner.resolve(import.specifier.0) == "./x"));
}
