#![allow(dead_code)]

use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::python::{
    PythonModuleMark, PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind,
    PYTHON_HOOKS, PYTHON_MAIN_MODULES, PYTHON_PATH_REFS, PYTHON_PROGRAMS, PYTHON_SCRIPT,
    PYTHON_SESSION_PLUGINS, PYTHON_SITES, PYTHON_STRING_TARGETS,
};
use soll_parser::traits::LanguageParser;
use soll_parser::{ParsedFile, PythonParser};

pub const DEFAULT_PATH: &str = "pkg/mod.py";

pub struct Parsed {
    pub file: ParsedFile,
    pub interner: Interner,
    pub diagnostics: DiagnosticBag,
    pub source: String,
}

pub fn parse(source: &str) -> Parsed {
    parse_at(DEFAULT_PATH, source)
}

pub fn parse_at(path: &str, source: &str) -> Parsed {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(path.to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let file = PythonParser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    Parsed {
        file,
        interner,
        diagnostics,
        source: source.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportView {
    pub specifier: String,
    pub names: Vec<(String, String)>,
    pub default: Option<String>,
    pub namespace: Option<String>,
    pub is_type_only: bool,
    pub is_side_effect: bool,
    pub is_dynamic: bool,
    pub span_text: String,
}

impl ImportView {
    pub fn new(specifier: &str, span_text: &str) -> Self {
        Self {
            specifier: specifier.to_string(),
            names: Vec::new(),
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            is_dynamic: false,
            span_text: span_text.to_string(),
        }
    }

    pub fn namespace(mut self, namespace: &str) -> Self {
        self.namespace = Some(namespace.to_string());
        self
    }

    pub fn names(mut self, names: &[(&str, &str)]) -> Self {
        self.names = names
            .iter()
            .map(|(imported, local)| (imported.to_string(), local.to_string()))
            .collect();
        self
    }

    pub fn type_only(mut self) -> Self {
        self.is_type_only = true;
        self
    }

    pub fn dynamic(mut self) -> Self {
        self.is_dynamic = true;
        self
    }
}

impl Parsed {
    pub fn text(&self, start: u32, end: u32) -> &str {
        &self.source[start as usize..end as usize]
    }

    pub fn imports(&self) -> Vec<ImportView> {
        self.file
            .imports
            .iter()
            .map(|record| ImportView {
                specifier: record.specifier.resolve(&self.interner).to_string(),
                names: record
                    .names
                    .iter()
                    .map(|name| {
                        (
                            name.imported.resolve(&self.interner).to_string(),
                            name.local.resolve(&self.interner).to_string(),
                        )
                    })
                    .collect(),
                default: record
                    .default
                    .map(|symbol| symbol.resolve(&self.interner).to_string()),
                namespace: record
                    .namespace
                    .map(|symbol| symbol.resolve(&self.interner).to_string()),
                is_type_only: record.is_type_only,
                is_side_effect: record.is_side_effect,
                is_dynamic: record.is_dynamic,
                span_text: self.text(record.span.start, record.span.end).to_string(),
            })
            .collect()
    }

    pub fn string_targets(&self) -> Vec<(String, String)> {
        self.file
            .annotations
            .get(&PYTHON_STRING_TARGETS)
            .unwrap_or_default()
            .into_iter()
            .map(|target| {
                let text = self.text(target.start, target.end).to_string();
                (target.target, text)
            })
            .collect()
    }

    pub fn main_modules(&self) -> Vec<(String, String)> {
        self.marks(self.file.annotations.get(&PYTHON_MAIN_MODULES))
    }

    pub fn session_plugins(&self) -> Vec<(String, String)> {
        self.marks(self.file.annotations.get(&PYTHON_SESSION_PLUGINS))
    }

    fn marks(&self, marks: Option<Vec<PythonModuleMark>>) -> Vec<(String, String)> {
        marks
            .unwrap_or_default()
            .into_iter()
            .map(|mark| {
                let text = self.text(mark.start, mark.end).to_string();
                (mark.module, text)
            })
            .collect()
    }

    pub fn programs(&self) -> Vec<(String, String)> {
        self.file
            .annotations
            .get(&PYTHON_PROGRAMS)
            .unwrap_or_default()
            .into_iter()
            .map(|word| {
                let text = self.text(word.start, word.end).to_string();
                (word.value, text)
            })
            .collect()
    }

    pub fn path_refs(&self) -> Vec<(PythonPathKind, PythonPathAnchor, String)> {
        self.file
            .annotations
            .get(&PYTHON_PATH_REFS)
            .unwrap_or_default()
            .into_iter()
            .map(|reference| (reference.kind, reference.anchor, reference.path))
            .collect()
    }

    pub fn sites(&self) -> Vec<(PythonSiteKind, Option<PythonSiteClass>)> {
        self.file
            .annotations
            .get(&PYTHON_SITES)
            .unwrap_or_default()
            .into_iter()
            .map(|site| (site.kind, site.class))
            .collect()
    }

    pub fn site_kinds(&self) -> Vec<PythonSiteKind> {
        self.sites().into_iter().map(|(kind, _)| kind).collect()
    }

    pub fn site_class(&self, kind: PythonSiteKind) -> Option<PythonSiteClass> {
        let sites: Vec<_> = self
            .sites()
            .into_iter()
            .filter(|(site_kind, _)| *site_kind == kind)
            .collect();
        assert_eq!(sites.len(), 1, "expected one {kind:?} site, got {sites:?}");
        sites.into_iter().next().and_then(|(_, class)| class)
    }

    pub fn hooks(&self) -> Option<Vec<String>> {
        self.file.annotations.get(&PYTHON_HOOKS)
    }

    pub fn script_marker(&self) -> Option<bool> {
        self.file.annotations.get(&PYTHON_SCRIPT)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics.len()
    }
}
