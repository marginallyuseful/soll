use std::path::Path;

use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;

fn extract(path: &str, source: &str) -> (Vec<String>, Vec<String>) {
    let mut fs = MemoryFs::new();
    let absolute = format!("/project/{path}");
    fs.add_file(&absolute, source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let fact = extract_file_fact(
        Path::new(&absolute),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &FactCollectorRegistry::new(),
    )
    .expect("a fact");
    let imports = fact
        .parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(&interner).to_string())
        .collect();
    let reports = diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::IncompleteParse)
        .map(|diagnostic| {
            format!(
                "{} {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                diagnostic.message
            )
        })
        .collect();
    (imports, reports)
}

#[test]
fn incomplete_parse_import_lost_by_the_scanner_is_recovered_and_reported() {
    let (imports, reports) = extract(
        "src/lost.ts",
        "import { a } from './a';\nif (a) /`/.test(a);\nimport { b } from './b';\nexport * from './c';\n",
    );

    assert_eq!(imports, ["./a", "./b", "./c"]);
    assert_eq!(
        reports,
        [
            "src/lost.ts the import scanner did not read 2 module statements ('./b', './c'); \
          the full parser recovered them"
        ]
    );
}

#[test]
fn incomplete_parse_module_extension_source_is_checked_too() {
    let (imports, reports) = extract(
        "src/lost.mjs",
        "import { a } from './a.mjs';\nif (a) /`/.test(a);\nimport { b } from './b.mjs';\n",
    );

    assert_eq!(imports, ["./a.mjs", "./b.mjs"]);
    assert_eq!(reports.len(), 1, "{reports:?}");
}

#[test]
fn incomplete_parse_import_text_in_a_template_literal_is_not_an_import() {
    let (imports, reports) = extract(
        "src/sample.ts",
        "import { a } from './a';\nexport const sample = `\nimport { ghost } from './ghost';\n`;\n",
    );

    assert_eq!(imports, ["./a"]);
    assert_eq!(reports, Vec::<String>::new());
}

#[test]
fn incomplete_parse_source_that_the_full_parser_cannot_read_is_reported() {
    let (imports, reports) = extract(
        "src/broken.ts",
        "import { a } from './a';\nconst text = `open\nimport { b } from './b';\n",
    );

    assert_eq!(imports, ["./a"]);
    assert_eq!(
        reports,
        [
            "src/broken.ts the import scanner did not read all module statements, and the full \
          parser could not read the file to recover them"
        ]
    );
}

#[test]
fn incomplete_parse_complete_source_has_no_report() {
    let (imports, reports) = extract(
        "src/complete.ts",
        "import { a } from './a';\nconst re = /[\"'`]/;\nimport { b } from './b';\n",
    );

    assert_eq!(imports, ["./a", "./b"]);
    assert_eq!(reports, Vec::<String>::new());
}
