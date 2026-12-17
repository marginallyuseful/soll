use std::path::{Path, PathBuf};

use soll_core::{Diagnostic, ErrorCode, FileId, LineColumn, Span};

#[derive(Debug)]
pub struct ImportSite<'a> {
    pub file: &'a Path,
    pub specifier: &'a str,
    pub span: Option<Span>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportTrace {
    Traced { file_id: FileId, path: PathBuf },
    External { package_name: String },
    Untraced(UnresolvedImport),
}

impl ImportTrace {
    pub fn untraced(&self) -> Option<&UnresolvedImport> {
        match self {
            ImportTrace::Untraced(evidence) => Some(evidence),
            ImportTrace::Traced { .. } | ImportTrace::External { .. } => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnresolvedImport {
    pub file: String,
    pub specifier: String,
    pub span: Option<Span>,
    pub location: Option<LineColumn>,
    pub reason: UnresolvedReason,
}

impl UnresolvedImport {
    pub fn at_site(site: &ImportSite<'_>, source: Option<&str>, reason: UnresolvedReason) -> Self {
        Self {
            file: site.file.display().to_string(),
            specifier: site.specifier.to_string(),
            span: site.span,
            location: site
                .span
                .zip(source)
                .map(|(span, source)| span.start_line_column(source)),
            reason,
        }
    }

    pub fn to_diagnostic(&self) -> Diagnostic {
        let diagnostic = Diagnostic::new(
            ErrorCode::UnresolvedImport,
            format!(
                "cannot resolve '{}' from '{}': {}",
                self.specifier,
                self.file,
                self.reason.describe()
            ),
        )
        .with_file(self.file.as_str())
        .with_help(UNTRACED_IMPORT_HELP);
        let diagnostic = match self.span {
            Some(span) => diagnostic.with_span(span),
            None => diagnostic,
        };
        match self.location {
            Some(location) => diagnostic.with_location(location),
            None => diagnostic,
        }
    }
}

const UNTRACED_IMPORT_HELP: &str =
    "the import graph has no edge for this import, so the affected set is incomplete; \
     run the full suite, or create the target file before the analysis";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedReason {
    RelativeTargetMissing,
    WorkspaceSubpathMissing { package: String },
    WorkspaceEntryMissing { package: String },
}

impl UnresolvedReason {
    pub fn describe(&self) -> String {
        match self {
            UnresolvedReason::RelativeTargetMissing => {
                "no discovered source file matches the relative path".to_string()
            }
            UnresolvedReason::WorkspaceSubpathMissing { package } => {
                format!("workspace package '{package}' has no source file for this subpath")
            }
            UnresolvedReason::WorkspaceEntryMissing { package } => {
                format!("workspace package '{package}' has no source entry file")
            }
        }
    }
}
