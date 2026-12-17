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
    pub fn to_diagnostic(&self) -> Diagnostic {
        Diagnostic::new(
            ErrorCode::UnresolvedImport,
            format!("cannot resolve '{}' from '{}'", self.specifier, self.file),
        )
        .with_file(self.file.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum UnresolvedReason {
    RelativeTargetMissing,
    WorkspaceSubpathMissing { package: String },
    WorkspaceEntryMissing { package: String },
}
