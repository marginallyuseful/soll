//! A program word that joins a parameter and a relative literal gets the class of the parameter.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathBase, PythonSiteClass, PythonSiteKind};

fn subprocess_classes(body: &str) -> Vec<Option<PythonSiteClass>> {
    let parsed: Parsed = parse_at(
        "tools/runner.py",
        &format!("import os, subprocess\nfrom pathlib import Path\n{body}"),
    );
    parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == PythonSiteKind::SubprocessUnresolved)
        .map(|(_, class)| class)
        .collect()
}

fn param(parameter: &str) -> Vec<Option<PythonSiteClass>> {
    vec![Some(PythonSiteClass::Param {
        function: "run".to_string(),
        parameter: parameter.to_string(),
        prefix: None,
    })]
}

fn unbounded() -> Vec<Option<PythonSiteClass>> {
    vec![Some(PythonSiteClass::Unbounded)]
}

fn run_with_program(program: &str) -> String {
    format!("def run(directory, name):\n    subprocess.run([{program}, \"--check\"])\n")
}

mod a_join_with_a_relative_literal {
    use super::*;

    #[test]
    fn gives_param_for_a_path_division_in_str() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(directory / \"tool\")")),
            param("directory")
        );
    }

    #[test]
    fn gives_param_for_a_path_division_of_a_path_conversion() {
        assert_eq!(
            subprocess_classes(&run_with_program("Path(directory) / \"bin\" / \"tool\"")),
            param("directory")
        );
    }

    #[test]
    fn gives_param_for_os_path_join() {
        assert_eq!(
            subprocess_classes(&run_with_program(
                "os.path.join(directory, \"bin\", \"tool\")"
            )),
            param("directory")
        );
    }

    #[test]
    fn gives_param_for_an_f_string_with_a_slash() {
        assert_eq!(
            subprocess_classes(&run_with_program("f\"{directory}/tool\"")),
            param("directory")
        );
    }

    #[test]
    fn gives_param_for_a_concatenation_with_a_slash() {
        assert_eq!(
            subprocess_classes(&run_with_program("directory + \"/tool\"")),
            param("directory")
        );
    }
}

mod other_program_words_keep_their_class {
    use super::*;

    #[test]
    fn a_whole_word_directory_parameter_gives_param() {
        assert_eq!(
            subprocess_classes(&run_with_program("directory")),
            param("directory")
        );
    }

    #[test]
    fn a_whole_word_program_parameter_gives_param() {
        assert_eq!(
            subprocess_classes("def run(program):\n    subprocess.run([program, \"--check\"])\n"),
            param("program")
        );
    }

    #[test]
    fn two_interpolated_parameters_give_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("f\"{directory}{name}\"")),
            unbounded()
        );
    }

    #[test]
    fn a_method_call_on_a_parameter_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("directory.upper()")),
            unbounded()
        );
    }

    #[test]
    fn a_parameter_as_the_right_operand_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(directory / name)")),
            unbounded()
        );
    }

    #[test]
    fn a_literal_directory_with_a_parameter_name_keeps_the_directory_prefix() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(\"bin\" / name)")),
            vec![Some(PythonSiteClass::Param {
                function: "run".to_string(),
                parameter: "name".to_string(),
                prefix: Some(PythonPathBase {
                    anchor: PythonPathAnchor::Cwd,
                    path: "bin".to_string(),
                }),
            })]
        );
    }

    #[test]
    fn an_absolute_literal_with_a_parameter_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(\"/usr\" / name)")),
            unbounded()
        );
    }

    #[test]
    fn an_absolute_literal_after_a_parameter_gives_no_site() {
        assert!(subprocess_classes(&run_with_program(
            "os.path.join(directory, \"/usr/bin/tool\")"
        ))
        .is_empty());
    }

    #[test]
    fn a_parent_step_after_a_parameter_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(directory / \"../tool\")")),
            unbounded()
        );
    }

    #[test]
    fn a_computed_right_operand_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("str(directory / tool_name())")),
            unbounded()
        );
    }

    #[test]
    fn a_concatenation_without_a_slash_gives_unbounded() {
        assert_eq!(
            subprocess_classes(&run_with_program("directory + \"tool\"")),
            unbounded()
        );
    }
}
