/// Byte-offset range within a source file, used to locate diagnostics.
///
/// Both `start` and `end` are zero-based byte offsets. Use this to map
/// errors back to their source location for user-facing messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

/// 1-based source location for user-facing diagnostic output.
///
/// Parsers that have access to row/column data (e.g. tree-sitter's
/// `node.start_position()`) should populate this so the CLI can
/// render precise `line:column` information instead of raw byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineColumn {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number.
    pub column: u32,
}

impl Span {
    /// Converts a byte offset within `source` to a 1-based line and column.
    ///
    /// Scans `source` up to `self.start` counting newlines. Returns `(1, 1)`
    /// for offset 0 or empty source. Column counts bytes from the last newline,
    /// matching the convention used by most editors and GitHub annotations.
    pub fn start_line_column(&self, source: &str) -> LineColumn {
        let offset = (self.start as usize).min(source.len());
        let before = &source[..offset];
        let line = before.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
        let last_newline = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
        let column = (offset - last_newline) as u32 + 1;
        LineColumn { line, column }
    }
}

/// Classifies the kind of error a [`Diagnostic`] represents.
///
/// Each variant maps to a distinct failure mode so consumers can filter
/// or handle specific categories programmatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    ParseError,
    /// The lightweight import scanner did not read every module statement
    /// of a file.
    ///
    /// Emitted when a second pass with the full parser finds an import or a
    /// re-export that the scanner left out, or when that pass cannot read the
    /// file. The affected set of the file can be incomplete, so consumers
    /// must not trust a narrow selection for it.
    IncompleteParse,
    /// File exceeded the size threshold and was excluded from analysis entirely.
    OversizedFile,
    UnresolvedImport,
    CycleDetected,
    MalformedPackageJson,
    /// tsconfig.json (or jsconfig.json) could not be parsed as valid JSON.
    MalformedTsconfig,
    WorkspaceDiscoveryFailed,
    IoError,
    /// A barrel file contains `export * from '…'` which prevents symbol-level
    /// affected-set analysis through that re-export.
    ///
    /// Emitted by the barrel classifier enrichment reducer so consumers can
    /// warn about star re-exports or fall back to coarse-grained propagation.
    StarExportInBarrel,
    /// A disabled provision would handle a pattern encountered during analysis.
    ///
    /// Emitted as an informational diagnostic when the pipeline encounters
    /// patterns that a disabled provision would handle better (e.g. extensionless
    /// specifiers when `file-relative` is disabled). The diagnostic message
    /// names the provision and suggests the corresponding `soll.toml` change.
    ProvisionAvailable,
}

impl ErrorCode {
    /// Returns `true` for diagnostic codes that are informational warnings
    /// rather than errors.
    pub fn is_warning(&self) -> bool {
        matches!(
            self,
            ErrorCode::StarExportInBarrel | ErrorCode::ProvisionAvailable
        )
    }

    pub fn name(&self) -> &'static str {
        match self {
            ErrorCode::ParseError => "ParseError",
            ErrorCode::IncompleteParse => "IncompleteParse",
            ErrorCode::OversizedFile => "OversizedFile",
            ErrorCode::UnresolvedImport => "UnresolvedImport",
            ErrorCode::CycleDetected => "CycleDetected",
            ErrorCode::MalformedPackageJson => "MalformedPackageJson",
            ErrorCode::MalformedTsconfig => "MalformedTsconfig",
            ErrorCode::WorkspaceDiscoveryFailed => "WorkspaceDiscoveryFailed",
            ErrorCode::IoError => "IoError",
            ErrorCode::StarExportInBarrel => "StarExportInBarrel",
            ErrorCode::ProvisionAvailable => "ProvisionAvailable",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [
            ErrorCode::ParseError,
            ErrorCode::IncompleteParse,
            ErrorCode::OversizedFile,
            ErrorCode::UnresolvedImport,
            ErrorCode::CycleDetected,
            ErrorCode::MalformedPackageJson,
            ErrorCode::MalformedTsconfig,
            ErrorCode::WorkspaceDiscoveryFailed,
            ErrorCode::IoError,
            ErrorCode::StarExportInBarrel,
            ErrorCode::ProvisionAvailable,
        ]
        .into_iter()
        .find(|code| code.name() == name)
    }
}

/// A single structured error or warning produced during analysis.
///
/// Built via the constructor [`Diagnostic::new`] and optional builder methods
/// (`with_file`, `with_span`, `with_location`, `with_help`) to attach location
/// and guidance. Use `with_location` when the parser has direct access to
/// row/column data so the CLI can render `line:column` without re-scanning
/// the source.
#[derive(Debug)]
pub struct Diagnostic {
    pub code: ErrorCode,
    pub message: String,
    pub file: Option<String>,
    pub span: Option<Span>,
    /// Pre-computed 1-based line and column position, if available.
    pub location: Option<LineColumn>,
    pub help: Option<String>,
}

impl Diagnostic {
    /// Creates a diagnostic with the given error code and human-readable message.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            file: None,
            span: None,
            location: None,
            help: None,
        }
    }

    /// Attaches the originating file path to this diagnostic.
    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    /// Attaches a source span so the diagnostic can be rendered with line/column context.
    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }

    /// Attaches a pre-computed 1-based line/column location to this diagnostic.
    ///
    /// Use this when the parser provides direct row/column data (e.g.
    /// tree-sitter's `node.start_position()`) so the CLI can emit `line:column`
    /// without re-scanning the source text.
    pub fn with_location(mut self, loc: LineColumn) -> Self {
        self.location = Some(loc);
        self
    }

    /// Attaches a help string suggesting how the user might fix the issue.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Returns `true` when this diagnostic is a warning (hidden by default).
    pub fn is_warning(&self) -> bool {
        self.code.is_warning()
    }
}

/// Accumulates [`Diagnostic`]s produced during a single analysis pass.
///
/// Acts as a lightweight sink so that analysis can continue after non-fatal
/// errors. Inspect with [`diagnostics()`](DiagnosticBag::diagnostics) or
/// consume with [`into_diagnostics()`](DiagnosticBag::into_diagnostics).
#[derive(Debug, Default)]
pub struct DiagnosticBag {
    diagnostics: Vec<Diagnostic>,
}

impl DiagnosticBag {
    /// Creates an empty bag.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a single diagnostic.
    pub fn push(&mut self, diag: Diagnostic) {
        self.diagnostics.push(diag);
    }

    /// Merges all diagnostics from `other` into this bag.
    pub fn extend(&mut self, other: DiagnosticBag) {
        self.diagnostics.extend(other.diagnostics);
    }

    /// Returns a slice of all collected diagnostics.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns a mutable slice of all collected diagnostics.
    ///
    /// Use this to post-hoc annotate diagnostics with context that was not
    /// available at the time they were pushed — for example, attaching the
    /// originating file path to diagnostics produced by a lower-level parser
    /// that does not know the file system location of the source it analysed.
    pub fn diagnostics_mut(&mut self) -> &mut [Diagnostic] {
        &mut self.diagnostics
    }

    /// Returns `true` if any diagnostics have been recorded.
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    /// Returns the number of diagnostics collected.
    pub fn len(&self) -> usize {
        self.diagnostics.len()
    }

    /// Returns `true` when no diagnostics have been collected.
    pub fn is_empty(&self) -> bool {
        self.diagnostics.is_empty()
    }

    /// Consumes the bag, returning the underlying vector.
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}
