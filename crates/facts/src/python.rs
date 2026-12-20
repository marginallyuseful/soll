//! Fact annotations for Python files.

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, LineColumn, RootRelativePath, Span};
use soll_parser::python::{
    is_named_test_module, PythonPathRef, PythonSite, PythonSiteClass, PythonSiteKind,
    PYTHON_PATH_REFS, PYTHON_SITES,
};
use soll_parser::traits::LanguageParser;
use soll_parser::types::{ImportRecord, ParsedFile};
use soll_parser::PythonParser;

use crate::custom::non_literal::{NonLiteralSpecifier, NON_LITERAL_IMPORTS};

/// Annotation key set to `true` on a Python file above the parse limit or that is not valid UTF-8.
///
/// The graph has no import of such a file, so its affected set is incomplete.
pub const PYTHON_OVERSIZED: AnnotationKey<bool> =
    AnnotationKey::new("python.oversized", TypeTag::Bool);

/// Copies the parser annotations, because the facts cache stores only the fact annotations.
/// The path refs and sites of the doctest examples join those of the code, so they get the same rules.
/// Each site with an unknown reach also becomes a [`NON_LITERAL_IMPORTS`] entry, so each run reports it.
pub(crate) fn fact_annotations(parsed: &Annotations, source: &str, path: &str) -> Annotations {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let mut annotations = parsed.clone();
    add_doctest_path_refs_and_sites(&mut annotations, source, path);
    let unknown_reach: Vec<NonLiteralSpecifier> = annotations
        .get(&PYTHON_SITES)
        .unwrap_or_default()
        .iter()
        .filter(|site| has_unknown_reach(site, file_name))
        .map(|site| non_literal_specifier(site, source))
        .collect();
    if !unknown_reach.is_empty() {
        annotations.set(&NON_LITERAL_IMPORTS, &unknown_reach);
    }
    annotations
}

/// Returns true when the annotations hold a path ref or a site, so the file needs a Python fact.
pub(crate) fn has_python_references(annotations: &Annotations) -> bool {
    !annotations
        .get(&PYTHON_PATH_REFS)
        .unwrap_or_default()
        .is_empty()
        || !annotations
            .get(&PYTHON_SITES)
            .unwrap_or_default()
            .is_empty()
}

fn has_unknown_reach(site: &PythonSite, file_name: &str) -> bool {
    match (site.kind, &site.class) {
        (PythonSiteKind::ExecOrEval | PythonSiteKind::SysModulesWrite, _) => false,
        (_, Some(PythonSiteClass::Bounded(_) | PythonSiteClass::Param { .. })) => false,
        (_, Some(PythonSiteClass::FixtureParam { .. })) => false,
        (PythonSiteKind::ReaderUnresolved, _) => {
            is_named_test_module(file_name) || is_doctest_text(file_name)
        }
        (_, Some(PythonSiteClass::Unbounded) | None) => true,
    }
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

const PYTHON_SUFFIX: &str = ".py";
const DOCTEST_PROMPT: &str = ">>>";
const DOCTEST_CONTINUATION: &str = "...";
const DOCTEST_TEXT_SUFFIXES: [&str; 3] = [".txt", ".rst", ".md"];

/// Returns true for a text file that pytest can collect as a doctest file.
/// soll reads its examples like the examples in the strings of a Python file.
pub fn is_doctest_text(path: &str) -> bool {
    DOCTEST_TEXT_SUFFIXES
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

/// Returns true for a text with a doctest prompt, so pytest can run an example of it.
pub fn has_doctest_prompt(content: &str) -> bool {
    content.contains(DOCTEST_PROMPT)
}

/// Returns true for a file that soll reads as Python: a `.py` file or a doctest text file.
/// Both can import modules, read files and hold sites of unknown reach.
pub fn is_python_or_doctest_text(path: &str) -> bool {
    path.ends_with(PYTHON_SUFFIX) || is_doctest_text(path)
}

fn add_doctest_path_refs_and_sites(annotations: &mut Annotations, source: &str, path: &str) {
    let mut path_refs = annotations.get(&PYTHON_PATH_REFS).unwrap_or_default();
    let mut sites = annotations.get(&PYTHON_SITES).unwrap_or_default();
    let (path_count, site_count) = (path_refs.len(), sites.len());
    let mut interner = Interner::new();
    let file_id = FileId::new(interner.intern(path));
    let path = RootRelativePath::new(path);
    for example in doctest_examples(source) {
        let Some(parsed) = parse_example(&example, &path, file_id, &mut interner) else {
            continue;
        };
        let example_refs = parsed
            .annotations
            .get(&PYTHON_PATH_REFS)
            .unwrap_or_default();
        path_refs.extend(example_refs.into_iter().map(|reference| PythonPathRef {
            start: example.source_offset(reference.start),
            end: example.source_offset(reference.end),
            ..reference
        }));
        let example_sites = parsed.annotations.get(&PYTHON_SITES).unwrap_or_default();
        sites.extend(
            example_sites
                .into_iter()
                .map(|site| example.source_site(site)),
        );
    }
    if path_refs.len() > path_count {
        annotations.set(&PYTHON_PATH_REFS, &path_refs);
    }
    if sites.len() > site_count {
        annotations.set(&PYTHON_SITES, &sites);
    }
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
    lines: Vec<CodeLine>,
}

struct CodeLine {
    code_start: u32,
    source_start: u32,
    line: u32,
    prefix_columns: u32,
}

impl DoctestExample {
    fn new(span: Span) -> Self {
        Self {
            code: String::new(),
            span,
            lines: Vec::new(),
        }
    }

    fn push_line(&mut self, code: &str, source_start: u32, line: u32, prefix_columns: u32) {
        self.lines.push(CodeLine {
            code_start: self.code.len() as u32,
            source_start,
            line,
            prefix_columns,
        });
        self.code.push_str(code);
        self.code.push('\n');
    }

    fn code_line(&self, code_offset: u32) -> &CodeLine {
        let index = self
            .lines
            .partition_point(|line| line.code_start <= code_offset);
        &self.lines[index.saturating_sub(1)]
    }

    fn source_offset(&self, code_offset: u32) -> u32 {
        let line = self.code_line(code_offset);
        line.source_start + (code_offset - line.code_start)
    }

    fn source_site(&self, site: PythonSite) -> PythonSite {
        let line = self.code_line(site.start);
        PythonSite {
            start: self.source_offset(site.start),
            end: self.source_offset(site.end),
            line: line.line,
            column: site.column + line.prefix_columns,
            ..site
        }
    }
}

fn doctest_examples(source: &str) -> Vec<DoctestExample> {
    let mut examples: Vec<DoctestExample> = Vec::new();
    let mut open = false;
    let mut offset = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += line.len();
        let text = line.trim_end_matches(['\n', '\r']);
        let stripped = text.trim_start();
        let end = (start + text.len()) as u32;
        let line_number = index as u32 + 1;
        let code_position = |code: &str| {
            let code_start = start + text.len() - code.len();
            let prefix_columns = text[..text.len() - code.len()].chars().count() as u32;
            (code_start as u32, prefix_columns)
        };
        if let Some(code) = prompt_code(stripped, DOCTEST_PROMPT) {
            let (code_start, prefix_columns) = code_position(code);
            let span = Span {
                start: (start + text.len() - stripped.len()) as u32,
                end,
            };
            let mut example = DoctestExample::new(span);
            example.push_line(code, code_start, line_number, prefix_columns);
            examples.push(example);
            open = true;
        } else if let (true, Some(code), Some(example)) = (
            open,
            prompt_code(stripped, DOCTEST_CONTINUATION),
            examples.last_mut(),
        ) {
            let (code_start, prefix_columns) = code_position(code);
            example.push_line(code, code_start, line_number, prefix_columns);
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
    let Some(parsed) = parse_example(example, path, file_id, interner) else {
        return Vec::new();
    };
    parsed
        .imports
        .into_iter()
        .map(|import| ImportRecord {
            span: example.span,
            ..import
        })
        .collect()
}

fn parse_example(
    example: &DoctestExample,
    path: &RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
) -> Option<ParsedFile> {
    let mut diagnostics = DiagnosticBag::new();
    let parsed = PythonParser.parse(&example.code, path, file_id, interner, &mut diagnostics);
    let has_syntax_error = diagnostics
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code == ErrorCode::ParseError);
    (!has_syntax_error).then_some(parsed)
}
