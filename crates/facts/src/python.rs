//! Fact annotations for Python files.

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{LineColumn, Span};
use soll_parser::python::{PythonSite, PythonSiteClass, PythonSiteKind, PYTHON_SITES};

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
