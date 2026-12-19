//! Records that keep a test selected when a subprocess, a reader or a literal names a repository file.

mod python_support;

use python_support::{parse, parse_at, Parsed};
use soll_parser::python::{
    PythonBound, PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind,
    PYTHON_PROGRAMS, PYTHON_TEST_LITERALS,
};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::{FileRead, Subprocess};
use PythonSiteKind::{ComputedMainModule, SubprocessUnresolved};

fn programs(parsed: &Parsed) -> Vec<String> {
    parsed
        .file
        .annotations
        .get(&PYTHON_PROGRAMS)
        .unwrap_or_default()
        .into_iter()
        .map(|word| word.value)
        .collect()
}

fn literals(source: &str) -> Vec<String> {
    parse_at("tests/test_a.py", source)
        .file
        .annotations
        .get(&PYTHON_TEST_LITERALS)
        .unwrap_or_default()
        .into_iter()
        .map(|literal| literal.value)
        .collect()
}

fn main_modules(parsed: &Parsed) -> Vec<String> {
    parsed
        .main_modules()
        .into_iter()
        .map(|(module, _)| module)
        .collect()
}

fn path(
    kind: PythonPathKind,
    anchor: PythonPathAnchor,
    path: &str,
) -> (PythonPathKind, PythonPathAnchor, String) {
    (kind, anchor, path.to_string())
}

fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix: None,
    })
}

mod a_cwd_parameter {
    use super::*;

    #[test]
    fn keeps_the_script_relative_to_the_process_directory_and_adds_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run_tool(*a, cwd=None):\n    subprocess.run([sys.executable, \"scripts/tool.py\", *a], cwd=cwd)\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "scripts/tool.py")));
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run_tool", "cwd"))));
    }
}

mod test_literals {
    use super::*;

    #[test]
    fn a_word_without_a_suffix_or_with_a_long_suffix_is_recorded() {
        let found = literals("f(\"demo-project\")\nf(\"sample-data.parquet\")\n");
        assert!(found.contains(&"demo-project".to_string()), "{found:?}");
        assert!(
            found.contains(&"sample-data.parquet".to_string()),
            "{found:?}"
        );
    }

    #[test]
    fn text_with_whitespace_is_not_recorded() {
        assert!(literals("f(\"two words\")\n").is_empty());
    }
}

mod any_call_argument {
    use super::*;

    #[test]
    fn an_anchored_path_or_a_path_literal_is_a_file_read() {
        let parsed = parse(
            "from pathlib import Path\nimport numpy as np\nimport pandas as pd\nHERE = Path(__file__).parent\npd.read_parquet(HERE / \"x.parquet\")\npd.read_json(HERE / \"x.json\")\nnp.loadtxt(HERE / \"x.txt\")\npd.read_excel(\"tests/data/x.xlsx\")\n",
        );
        let refs = parsed.path_refs();
        assert!(
            refs.contains(&path(FileRead, FileDir, "x.parquet")),
            "{refs:?}"
        );
        assert!(
            refs.contains(&path(FileRead, FileDir, "x.json")),
            "{refs:?}"
        );
        assert!(refs.contains(&path(FileRead, FileDir, "x.txt")), "{refs:?}");
        assert!(
            refs.contains(&path(FileRead, Cwd, "tests/data/x.xlsx")),
            "{refs:?}"
        );
    }

    #[test]
    fn a_keyword_argument_with_an_anchored_path_is_a_file_read() {
        let parsed = parse(
            "from pathlib import Path\nHERE = Path(__file__).parent\nload(source=HERE / \"x.toml\")\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(FileRead, FileDir, "x.toml")));
    }

    #[test]
    fn an_open_call_is_recorded_once() {
        let parsed = parse("open(\"data/x.txt\")\n");
        assert_eq!(parsed.path_refs(), vec![path(FileRead, Cwd, "data/x.txt")]);
    }
}

mod a_computed_main_module {
    use super::*;

    #[test]
    fn keeps_the_module_prefix() {
        let parsed = parse(
            "import pytest, runpy, subprocess, sys\n@pytest.mark.parametrize(\"name\", [\"basic\"])\ndef test_e(name):\n    subprocess.run([sys.executable, \"-m\", f\"examples.{name}\"])\n    runpy.run_module(f\"examples.{name}\")\n",
        );
        let prefix = Some(PythonSiteClass::Bounded(PythonBound::Prefix(
            "examples.".to_string(),
        )));
        let sites: Vec<_> = parsed
            .sites()
            .into_iter()
            .filter(|(kind, _)| *kind == ComputedMainModule)
            .collect();
        assert_eq!(
            sites,
            vec![
                (ComputedMainModule, prefix.clone()),
                (ComputedMainModule, prefix)
            ]
        );
    }
}

mod an_interpreter_word {
    use super::*;

    #[test]
    fn as_an_option_value_does_not_hide_the_program() {
        let parsed = parse("import subprocess\nsubprocess.run([\"mycli\", \"init\", \"--lang\", \"python\", \"out\"])\n");
        assert_eq!(programs(&parsed), vec!["mycli", "init", "python", "out"]);
        assert!(parsed.path_refs().is_empty());
    }

    #[test]
    fn after_an_option_does_not_hide_the_program() {
        let parsed = parse(
            "import subprocess\nsubprocess.run([\"virtualenv\", \"-p\", \"python3\", \"venv\"])\n",
        );
        assert!(programs(&parsed).contains(&"virtualenv".to_string()));
        assert!(parsed.path_refs().is_empty());
    }

    #[test]
    fn after_a_wrapper_runs_the_script() {
        for wrapper in [
            "\"env\", \"A=1\"",
            "\"uv\", \"run\", \"--with\", \"pytest\"",
            "\"poetry\", \"run\"",
            "\"pipenv\", \"run\"",
            "\"pdm\", \"run\"",
            "\"hatch\", \"run\"",
            "\"conda\", \"run\", \"-n\", \"dev\"",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run([{wrapper}, \"python\", \"scripts/x.py\"])\n"
            ));
            assert_eq!(
                parsed.path_refs(),
                vec![path(Subprocess, Cwd, "scripts/x.py")],
                "{wrapper}"
            );
            assert!(!programs(&parsed).is_empty(), "{wrapper}");
        }
    }
}

mod a_mutated_command_list {
    use super::*;

    #[test]
    fn an_appended_parameter_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run(script):\n    cmd = [sys.executable]\n    cmd.append(script)\n    subprocess.run(cmd)\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run", "script"))));
    }

    #[test]
    fn an_extended_list_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run():\n    cmd = [sys.executable]\n    cmd.extend([\"scripts/x.py\"])\n    subprocess.run(cmd)\n",
        );
        assert!(parsed.site_kinds().contains(&SubprocessUnresolved));
    }
}

mod a_shell_cd {
    use super::*;

    #[test]
    fn moves_the_script_of_the_next_segment() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"cd examples && python run.py\", shell=True)\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "examples/run.py")));
    }

    #[test]
    fn moves_a_relative_program_word() {
        let parsed = parse(
            "import subprocess\nsubprocess.run([\"bash\", \"-c\", \"cd scripts && ./build.sh\"])\n",
        );
        assert!(programs(&parsed).contains(&"scripts/build.sh".to_string()));
    }

    #[test]
    fn with_a_computed_target_gives_a_site() {
        let parsed = parse(
            "import subprocess\ndef run(directory):\n    subprocess.run(f\"cd {directory} && python run.py\", shell=True)\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run", "directory"))));
    }
}

mod a_module_with_a_cwd {
    use super::*;

    #[test]
    fn adds_the_module_files_under_the_directory() {
        let parsed = parse(
            "from pathlib import Path\nimport subprocess, sys\nEX = Path(__file__).parent / \"examples\"\nsubprocess.run([sys.executable, \"-m\", \"app.cli\"], cwd=EX)\n",
        );
        let refs = parsed.path_refs();
        assert!(
            refs.contains(&path(Subprocess, FileDir, "examples/app/cli.py")),
            "{refs:?}"
        );
        assert!(
            refs.contains(&path(Subprocess, FileDir, "examples/app/cli/__main__.py")),
            "{refs:?}"
        );
        assert_eq!(main_modules(&parsed), vec!["app.cli"]);
    }

    #[test]
    fn with_a_computed_cwd_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run(directory):\n    subprocess.run([sys.executable, \"-m\", \"app\"], cwd=directory)\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run", "directory"))));
        assert_eq!(main_modules(&parsed), vec!["app"]);
    }
}

mod a_module_flag_after_a_program {
    use super::*;

    #[test]
    fn is_kept_when_pytest_is_an_option_value() {
        let parsed = parse("import subprocess\nsubprocess.run([\"uv\", \"run\", \"--with\", \"pytest\", \"-m\", \"pkg.cli\"])\n");
        assert_eq!(main_modules(&parsed), vec!["pkg.cli"]);
    }

    #[test]
    fn is_not_a_module_for_programs_with_another_meaning() {
        for program in ["hg", "svn", "docker"] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run([\"{program}\", \"run\", \"-m\", \"msg\"])\n"
            ));
            assert!(main_modules(&parsed).is_empty(), "{program}");
        }
    }
}
