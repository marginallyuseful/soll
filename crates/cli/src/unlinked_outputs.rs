use soll_graph::reducer::builtins::read_inputs::UNLINKED_OUTPUT_MARKER;

use crate::output::CliError;

const SHOWN_PLACES: usize = 3;

fn is_unlinked_output(error: &CliError) -> bool {
    error.message.contains(UNLINKED_OUTPUT_MARKER)
}

fn place_of(error: &CliError) -> String {
    match (&error.file, error.line) {
        (Some(file), Some(line)) => format!("{file}:{line}"),
        (Some(file), None) => file.clone(),
        (None, _) => error.message.clone(),
    }
}

fn summary_of(places: &[String]) -> CliError {
    let shown: Vec<&str> = places
        .iter()
        .take(SHOWN_PLACES)
        .map(String::as_str)
        .collect();
    CliError {
        code: "DIAGNOSTIC".to_string(),
        message: format!(
            "cannot link {} files to the source of a git-ignored output; first {}: {}",
            places.len(),
            shown.len(),
            shown.join(", ")
        ),
        file: None,
        line: None,
        column: None,
        help: Some(
            "declare each output in its package manifest, or run with --explain to list each place"
                .to_string(),
        ),
    }
}

pub fn group_unlinked_outputs(errors: Vec<CliError>, detailed: bool) -> Vec<CliError> {
    let (mut unlinked, mut grouped): (Vec<CliError>, Vec<CliError>) =
        errors.into_iter().partition(is_unlinked_output);
    if unlinked.len() < 2 {
        grouped.extend(unlinked);
        return grouped;
    }
    unlinked.sort_by_key(place_of);
    let mut places: Vec<String> = unlinked.iter().map(place_of).collect();
    places.dedup();
    grouped.push(summary_of(&places));
    if detailed {
        grouped.extend(unlinked);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlinked(file: &str, line: u32) -> CliError {
        CliError {
            code: "DIAGNOSTIC".to_string(),
            message: format!("cannot link '{file}{UNLINKED_OUTPUT_MARKER}dist/a.js': x"),
            file: Some(file.to_string()),
            line: Some(line),
            column: Some(1),
            help: None,
        }
    }

    fn other() -> CliError {
        CliError {
            code: "DIAGNOSTIC".to_string(),
            message: "another diagnostic".to_string(),
            file: None,
            line: None,
            column: None,
            help: None,
        }
    }

    #[test]
    fn one_unlinked_output_stays_as_it_is() {
        let grouped = group_unlinked_outputs(vec![unlinked("a.ts", 4), other()], false);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[1].file.as_deref(), Some("a.ts"));
    }

    #[test]
    fn many_unlinked_outputs_give_one_line_and_keep_other_diagnostics() {
        let errors = vec![
            unlinked("d.ts", 1),
            other(),
            unlinked("b.ts", 2),
            unlinked("c.ts", 3),
            unlinked("a.ts", 4),
            unlinked("a.ts", 4),
        ];
        let grouped = group_unlinked_outputs(errors, false);
        assert_eq!(grouped.len(), 2);
        assert_eq!(
            grouped[1].message,
            "cannot link 4 files to the source of a git-ignored output; first 3: a.ts:4, b.ts:2, c.ts:3"
        );
    }

    #[test]
    fn detailed_output_adds_each_place_after_the_line() {
        let errors = vec![unlinked("b.ts", 2), unlinked("a.ts", 4)];
        let grouped = group_unlinked_outputs(errors, true);
        assert_eq!(grouped.len(), 3);
        assert_eq!(grouped[1].file.as_deref(), Some("a.ts"));
    }
}
