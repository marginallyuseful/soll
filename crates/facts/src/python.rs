//! Fact annotations for Python files.

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, LineColumn, RootRelativePath, Span};
use soll_parser::python::{PythonSite, PythonSiteClass, PythonSiteKind, PYTHON_SITES};
use soll_parser::traits::LanguageParser;
use soll_parser::types::ImportRecord;
use soll_parser::PythonParser;

use crate::custom::non_literal::{NonLiteralSpecifier, NON_LITERAL_IMPORTS};

/// Annotation key set to `true` on a Python file above the parse limit.
///
/// The graph has no import of such a file, so its affected set is incomplete.
pub const PYTHON_OVERSIZED: AnnotationKey<bool> =
    AnnotationKey::new("python.oversized", TypeTag::Bool);

/// Copies the parser annotations, because the facts cache stores only the fact annotations.
/// Each site with an unknown reach also becomes a [`NON_LITERAL_IMPORTS`] entry, so each run reports it.
pub(crate) fn fact_annotations(parsed: &Annotations, source: &str, path: &str) -> Annotations {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let unknown_reach: Vec<NonLiteralSpecifier> = parsed
        .get(&PYTHON_SITES)
        .unwrap_or_default()
        .iter()
        .filter(|site| has_unknown_reach(site, file_name))
        .map(|site| non_literal_specifier(site, source))
        .collect();
    let mut annotations = parsed.clone();
    if !unknown_reach.is_empty() {
        annotations.set(&NON_LITERAL_IMPORTS, &unknown_reach);
    }
    annotations
}

fn has_unknown_reach(site: &PythonSite, file_name: &str) -> bool {
    match (site.kind, &site.class) {
        (PythonSiteKind::ExecOrEval | PythonSiteKind::SysModulesWrite, _) => false,
        (_, Some(PythonSiteClass::Bounded(_) | PythonSiteClass::Param { .. })) => false,
        (PythonSiteKind::ReaderUnresolved, _) => is_test_module(file_name),
        (_, Some(PythonSiteClass::Unbounded) | None) => true,
    }
}

fn is_test_module(file_name: &str) -> bool {
    file_name == "conftest.py"
        || (file_name.starts_with("test_") && file_name.ends_with(".py"))
        || file_name.ends_with("_test.py")
}

fn non_literal_specifier(site: &PythonSite, source: &str) -> NonLiteralSpecifier {
    let text = source
        .get(site.start as usize..site.end as usize)
        .unwrap_or_default();
    NonLiteralSpecifier::located(
        text,
        Span {
            start: site.start,
            end: site.end,
        },
        LineColumn {
            line: site.line,
            column: site.column,
        },
    )
}

const DOCTEST_PROMPT: &str = ">>>";
const DOCTEST_CONTINUATION: &str = "...";
const DOCTEST_TEXT_SUFFIXES: [&str; 3] = [".txt", ".rst", ".md"];

/// Returns true for a text file that pytest can collect as a doctest file.
/// soll reads its examples like the examples in the strings of a Python file.
pub(crate) fn is_doctest_text(path: &str) -> bool {
    DOCTEST_TEXT_SUFFIXES
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

/// Parses each doctest example of `source` and returns its imports.
/// pytest runs the examples of `--doctest-modules` and of doctest text files, so their imports load modules.
/// An example with a syntax error gives no import and no report. Each span is the span of the example in `source`.
pub(crate) fn doctest_imports(
    source: &str,
    path: &RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
) -> Vec<ImportRecord> {
    doctest_examples(source)
        .into_iter()
        .flat_map(|example| example_imports(&example, path, file_id, interner))
        .collect()
}

struct DoctestExample {
    code: String,
    span: Span,
}

fn doctest_examples(source: &str) -> Vec<DoctestExample> {
    let mut examples: Vec<DoctestExample> = Vec::new();
    let mut open = false;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let text = line.trim_end_matches(['\n', '\r']);
        let stripped = text.trim_start();
        let end = (start + text.len()) as u32;
        if let Some(code) = prompt_code(stripped, DOCTEST_PROMPT) {
            examples.push(DoctestExample {
                code: format!("{code}\n"),
                span: Span {
                    start: (start + text.len() - stripped.len()) as u32,
                    end,
                },
            });
            open = true;
        } else if let (true, Some(code), Some(example)) = (
            open,
            prompt_code(stripped, DOCTEST_CONTINUATION),
            examples.last_mut(),
        ) {
            example.code.push_str(code);
            example.code.push('\n');
            example.span.end = end;
        } else {
            open = false;
        }
    }
    examples
}

fn prompt_code<'l>(stripped: &'l str, prompt: &str) -> Option<&'l str> {
    let rest = stripped.strip_prefix(prompt)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix(' ')
    }
}

fn example_imports(
    example: &DoctestExample,
    path: &RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
) -> Vec<ImportRecord> {
    let mut diagnostics = DiagnosticBag::new();
    let parsed = PythonParser.parse(&example.code, path, file_id, interner, &mut diagnostics);
    let has_syntax_error = diagnostics
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code == ErrorCode::ParseError);
    if has_syntax_error {
        return Vec::new();
    }
    parsed
        .imports
        .into_iter()
        .map(|import| ImportRecord {
            span: example.span,
            ..import
        })
        .collect()
}
