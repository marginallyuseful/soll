use serde::{Deserialize, Serialize};
use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{Diagnostic, DiagnosticBag, ErrorCode, LineColumn, Span};

pub const INCOMPLETE_PARSE: AnnotationKey<IncompleteParse> =
    AnnotationKey::new("incomplete_parse", TypeTag::IncompleteParse);

const INCOMPLETE_PARSE_HELP: &str =
    "the import scanner lost its position in this file, so the affected set can be incomplete; \
     run the full suite for a change to this file and report the source construct";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncompleteParse {
    Unreadable,
    Recovered {
        specifiers: Vec<String>,
        start: u32,
        end: u32,
        line: u32,
        column: u32,
    },
}

impl soll_core::annotations::OrderedPayload for IncompleteParse {}

impl IncompleteParse {
    pub fn recovered(specifiers: Vec<String>, first: Span, source: &str) -> Self {
        let location = first.start_line_column(source);
        Self::Recovered {
            specifiers,
            start: first.start,
            end: first.end,
            line: location.line,
            column: location.column,
        }
    }

    fn to_diagnostic(&self, file: &str) -> Diagnostic {
        let diagnostic = match self {
            Self::Unreadable => Diagnostic::new(
                ErrorCode::IncompleteParse,
                "the import scanner did not read all module statements, and the full parser \
                 could not read the file to recover them",
            ),
            Self::Recovered {
                specifiers,
                start,
                end,
                line,
                column,
            } => {
                let message = match specifiers.as_slice() {
                    [specifier] => format!(
                        "the import scanner did not read 1 module statement ('{specifier}'); \
                         the full parser recovered it"
                    ),
                    _ => format!(
                        "the import scanner did not read {} module statements ('{}'); \
                         the full parser recovered them",
                        specifiers.len(),
                        specifiers.join("', '")
                    ),
                };
                Diagnostic::new(ErrorCode::IncompleteParse, message)
                    .with_span(Span {
                        start: *start,
                        end: *end,
                    })
                    .with_location(LineColumn {
                        line: *line,
                        column: *column,
                    })
            }
        };
        diagnostic.with_file(file).with_help(INCOMPLETE_PARSE_HELP)
    }
}

pub fn report_incomplete_parse(
    annotations: &Annotations,
    file: &str,
    diagnostics: &mut DiagnosticBag,
) {
    if let Some(report) = annotations.get(&INCOMPLETE_PARSE) {
        diagnostics.push(report.to_diagnostic(file));
    }
}
