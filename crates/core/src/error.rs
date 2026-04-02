/// Byte-offset range within a source file, used to locate diagnostics.
///
/// Both `start` and `end` are zero-based byte offsets. Use this to map
/// errors back to their source location for user-facing messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

/// Classifies the kind of error a [`Diagnostic`] represents.
///
/// Each variant maps to a distinct failure mode so consumers can filter
/// or handle specific categories programmatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    ParseError,
    UnresolvedImport,
    CycleDetected,
    MalformedPackageJson,
    WorkspaceDiscoveryFailed,
    IoError,
}

/// A single structured error or warning produced during analysis.
///
/// Built via the constructor [`Diagnostic::new`] and optional builder methods
/// (`with_file`, `with_span`, `with_help`) to attach location and guidance.
#[derive(Debug)]
pub struct Diagnostic {
    pub code: ErrorCode,
    pub message: String,
    pub file: Option<String>,
    pub span: Option<Span>,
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

    /// Attaches a help string suggesting how the user might fix the issue.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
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
