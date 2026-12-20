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
    }

    #[test]
    fn after_an_option_does_not_hide_the_program() {
        let parsed = parse(
            "import subprocess\nsubprocess.run([\"virtualenv\", \"-p\", \"python3\", \"venv\"])\n",
        );
        assert!(programs(&parsed).contains(&"virtualenv".to_string()));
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
        assert!(
            refs.contains(&path(Subprocess, FileDir, "examples/app/__init__.py")),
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

mod an_interpreter_after_a_launcher {
    use super::*;

    #[test]
    fn runs_the_script_in_a_list() {
        for launcher in [
            "\"timeout\", \"60\", sys.executable",
            "\"xvfb-run\", \"-a\", \"python\"",
            "\"mpirun\", \"-n\", \"2\", sys.executable",
            "\"sudo\", \"python3\"",
        ] {
            let parsed = parse(&format!(
                "import subprocess, sys\nsubprocess.run([{launcher}, \"scripts/x.py\"])\n"
            ));
            assert!(
                parsed
                    .path_refs()
                    .contains(&path(Subprocess, Cwd, "scripts/x.py")),
                "{launcher}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn runs_the_script_in_a_shell_string() {
        for command in [
            "subprocess.run(\"PYTHONPATH=. python scripts/x.py\", shell=True)",
            "subprocess.run([\"bash\", \"-c\", \"FOO=1 python scripts/x.py\"])",
            "subprocess.run(\"exec python scripts/x.py\", shell=True)",
        ] {
            let parsed = parse(&format!("import subprocess\n{command}\n"));
            assert!(
                parsed
                    .path_refs()
                    .contains(&path(Subprocess, Cwd, "scripts/x.py")),
                "{command}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn with_computed_code_gives_an_unbounded_site() {
        let parsed = parse(
            "import subprocess, sys\ndef f(code):\n    subprocess.run([\"timeout\", \"60\", sys.executable, \"-c\", code])\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, Some(PythonSiteClass::Unbounded))));
    }

    #[test]
    fn with_a_script_parameter_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef f(script):\n    subprocess.run([\"nice\", sys.executable, script])\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("f", "script"))));
    }

    #[test]
    fn with_a_module_parameter_gives_a_main_module_site() {
        let parsed = parse(
            "import subprocess, sys\ndef f(mod):\n    subprocess.run([\"timeout\", \"5\", sys.executable, \"-m\", mod])\n",
        );
        assert!(
            parsed
                .sites()
                .contains(&(ComputedMainModule, param("f", "mod"))),
            "{:?}",
            parsed.sites()
        );
    }
}

mod a_shell_cd_target {
    use super::*;

    #[test]
    fn with_an_expansion_keeps_the_unmoved_script_and_adds_a_site() {
        for target in [
            "$ROOT",
            "\\\"$(git rev-parse --show-toplevel)\\\"",
            "`pwd`",
            "~/src",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"cd {target} && python scripts/x.py\", shell=True)\n"
            ));
            let refs = parsed.path_refs();
            assert!(
                refs.contains(&path(Subprocess, Cwd, "scripts/x.py")),
                "{target}: {refs:?}"
            );
            assert!(
                refs.iter().all(|(_, _, file)| file == "scripts/x.py"),
                "{target}: {refs:?}"
            );
            assert!(
                parsed.site_kinds().contains(&SubprocessUnresolved),
                "{target}"
            );
        }
    }

    #[test]
    fn with_an_expansion_does_not_move_a_program_word() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"cd $TMP && ./scripts/build.sh\", shell=True)\n",
        );
        assert!(parsed
            .path_refs()
            .iter()
            .all(|(_, _, file)| !file.contains('$')));
        assert!(programs(&parsed).iter().all(|word| !word.contains('$')));
    }
}

mod a_shell_cd_separator {
    use super::*;

    #[test]
    fn without_a_kept_directory_keeps_the_unmoved_script() {
        for command in [
            "cd examples | python run.py",
            "cd examples & python run.py",
            "cd build || python run.py",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
            ));
            assert!(
                parsed
                    .path_refs()
                    .contains(&path(Subprocess, Cwd, "run.py")),
                "{command}"
            );
        }
    }

    #[test]
    fn with_a_kept_directory_adds_the_moved_script_to_the_unmoved_script() {
        for command in [
            "cd examples && python run.py",
            "cd examples; python run.py",
            "cd examples\\npython run.py",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
            ));
            let refs = parsed.path_refs();
            assert!(
                refs.contains(&path(Subprocess, Cwd, "run.py")),
                "{command}: {refs:?}"
            );
            assert!(
                refs.contains(&path(Subprocess, Cwd, "examples/run.py")),
                "{command}: {refs:?}"
            );
        }
    }
}

mod an_argv_token_with_a_file_anchor {
    use super::*;

    #[test]
    fn is_recorded() {
        let parsed = parse(
            "import subprocess\nfrom pathlib import Path\nHERE = Path(__file__).parent\ndef f(out):\n    subprocess.run([\"diff\", HERE / \"golden.txt\", out])\n",
        );
        assert!(
            parsed
                .path_refs()
                .contains(&path(Subprocess, FileDir, "golden.txt")),
            "{:?}",
            parsed.path_refs()
        );
    }
}

mod a_computed_cwd_argument {
    use super::*;

    #[test]
    fn with_a_slash_or_a_suffix_is_a_file_read() {
        for argument in [
            "DATA",
            "Path(\"tests/data/x.parquet\")",
            "os.path.join(\"tests\", \"data\", \"x.parquet\")",
        ] {
            let parsed = parse(&format!(
                "import os\nimport pandas as pd\nfrom pathlib import Path\nDATA = \"tests/data/x.parquet\"\npd.read_parquet({argument})\n"
            ));
            assert!(
                parsed
                    .path_refs()
                    .contains(&path(FileRead, Cwd, "tests/data/x.parquet")),
                "{argument}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn naming_the_process_directory_is_not_recorded() {
        let parsed =
            parse("import pandas as pd\nfrom pathlib import Path\npd.read_parquet(Path(\".\"))\n");
        assert!(parsed.path_refs().is_empty(), "{:?}", parsed.path_refs());
    }
}

mod a_combined_command_list {
    use super::*;

    #[test]
    fn with_a_mutated_operand_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run(script):\n    cmd = [sys.executable]\n    extra = []\n    extra.append(script)\n    subprocess.run(cmd + extra)\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run", "script"))));
    }

    #[test]
    fn with_a_mutated_splat_gives_a_site() {
        let parsed = parse(
            "import subprocess, sys\ndef run(script):\n    extra = []\n    extra.append(script)\n    subprocess.run([sys.executable, *extra])\n",
        );
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, param("run", "script"))));
    }
}

mod an_interpreter_after_an_unknown_launcher_option {
    use super::*;

    const LAUNCHERS: [&str; 2] = ["\"runner\", \"-x\"", "\"stdbuf\", \"-oL\""];

    #[test]
    fn runs_the_script() {
        for launcher in LAUNCHERS {
            let parsed = parse(&format!(
                "import subprocess, sys\nsubprocess.run([{launcher}, sys.executable, \"scripts/x.py\"])\n"
            ));
            assert!(
                parsed
                    .path_refs()
                    .contains(&path(Subprocess, Cwd, "scripts/x.py")),
                "{launcher}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn runs_the_script_in_a_shell_string() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"stdbuf -oL python scripts/x.py\", shell=True)\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "scripts/x.py")));
    }

    #[test]
    fn with_computed_code_gives_an_unbounded_site() {
        for launcher in LAUNCHERS {
            let parsed = parse(&format!(
                "import subprocess, sys\ndef f(code):\n    subprocess.run([{launcher}, sys.executable, \"-c\", code])\n"
            ));
            assert!(
                parsed
                    .sites()
                    .contains(&(SubprocessUnresolved, Some(PythonSiteClass::Unbounded))),
                "{launcher}: {:?}",
                parsed.sites()
            );
        }
    }

    #[test]
    fn with_a_script_parameter_gives_a_site() {
        for launcher in LAUNCHERS {
            let parsed = parse(&format!(
                "import subprocess, sys\ndef f(script):\n    subprocess.run([{launcher}, sys.executable, script])\n"
            ));
            assert!(
                parsed
                    .sites()
                    .contains(&(SubprocessUnresolved, param("f", "script"))),
                "{launcher}: {:?}",
                parsed.sites()
            );
        }
    }

    #[test]
    fn with_a_module_parameter_gives_a_main_module_site() {
        for launcher in LAUNCHERS {
            let parsed = parse(&format!(
                "import subprocess, sys\ndef f(mod):\n    subprocess.run([{launcher}, sys.executable, \"-m\", mod])\n"
            ));
            assert!(
                parsed
                    .sites()
                    .contains(&(ComputedMainModule, param("f", "mod"))),
                "{launcher}: {:?}",
                parsed.sites()
            );
        }
    }
}

mod a_shell_cd_before_another_operator {
    use super::*;

    fn assert_moved_and_unmoved(command: &str) {
        let parsed = parse(&format!(
            "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
        ));
        let refs = parsed.path_refs();
        assert!(
            refs.contains(&path(Subprocess, Cwd, "examples/run.py")),
            "{command}: {refs:?}"
        );
        assert!(
            refs.contains(&path(Subprocess, Cwd, "run.py")),
            "{command}: {refs:?}"
        );
    }

    #[test]
    fn keeps_the_directory_after_an_alternative_for_the_next_list_item() {
        for command in [
            "cd examples || exit 1; python run.py",
            "cd examples || exit 1\\npython run.py",
            "true && cd examples || exit 1; python run.py",
        ] {
            assert_moved_and_unmoved(command);
        }
    }

    #[test]
    fn keeps_the_directory_in_a_shell_argument_after_an_alternative() {
        let parsed = parse(
            "import subprocess\nsubprocess.run([\"bash\", \"-c\", \"cd examples || exit; python run.py\"])\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "examples/run.py")));
    }

    #[test]
    fn keeps_the_directory_after_a_redirection_with_an_ampersand() {
        for command in [
            "cd examples 2>&1 && python run.py",
            "cd examples >/dev/null 2>&1 && python run.py",
            "cd examples >&2 && python run.py",
            "cd examples &>/dev/null && python run.py",
        ] {
            assert_moved_and_unmoved(command);
        }
    }

    #[test]
    fn in_a_subshell_moves_the_script_of_the_subshell() {
        for command in [
            "(cd examples && python run.py)",
            "cd examples && (python run.py)",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
            ));
            let mut refs = parsed.path_refs();
            refs.sort_by(|left, right| left.2.cmp(&right.2));
            refs.dedup();
            assert_eq!(
                refs,
                vec![
                    path(Subprocess, Cwd, "examples/run.py"),
                    path(Subprocess, Cwd, "run.py"),
                ],
                "{command}"
            );
        }
    }
}

mod an_interpreter_argument_with_a_file_anchor {
    use super::*;

    #[test]
    fn is_recorded() {
        for arguments in [
            "HERE / \"golden.txt\"",
            "\"--golden\", HERE / \"golden.txt\"",
        ] {
            let parsed = parse(&format!(
                "import subprocess, sys\nfrom pathlib import Path\nHERE = Path(__file__).parent\nsubprocess.run([sys.executable, \"scripts/x.py\", {arguments}])\n"
            ));
            let refs = parsed.path_refs();
            assert!(
                refs.contains(&path(Subprocess, FileDir, "golden.txt")),
                "{arguments}: {refs:?}"
            );
            assert!(
                refs.contains(&path(Subprocess, Cwd, "scripts/x.py")),
                "{arguments}: {refs:?}"
            );
        }
    }

    #[test]
    fn as_the_script_is_recorded_once() {
        let parsed = parse(
            "import subprocess, sys\nfrom pathlib import Path\nHERE = Path(__file__).parent\nsubprocess.run([sys.executable, HERE / \"tool.py\"])\n",
        );
        assert_eq!(
            parsed.path_refs(),
            vec![path(Subprocess, FileDir, "tool.py")]
        );
    }
}

mod a_shell_cd_with_a_redirection_before_the_target {
    use super::*;

    #[test]
    fn moves_the_script_to_the_target() {
        for redirection in ["2>/dev/null", ">/dev/null 2>&1", "<in.txt", ">&2"] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"cd {redirection} examples && python run.py\", shell=True)\n"
            ));
            let mut refs = parsed.path_refs();
            refs.retain(|reference| reference.0 == Subprocess);
            refs.sort_by(|left, right| left.2.cmp(&right.2));
            assert_eq!(
                refs,
                vec![
                    path(Subprocess, Cwd, "examples/run.py"),
                    path(Subprocess, Cwd, "run.py"),
                ],
                "{redirection}"
            );
        }
    }
}

mod a_shell_cd_segment {
    use super::*;

    #[test]
    fn records_its_program_words() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"cd examples && python run.py\", shell=True)\n",
        );
        let words = programs(&parsed);
        assert!(words.contains(&"cd".to_string()), "{words:?}");
        assert!(words.contains(&"examples".to_string()), "{words:?}");
    }
}

fn shell_refs(command: &str) -> Vec<(PythonPathKind, PythonPathAnchor, String)> {
    parse(&format!(
        "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
    ))
    .path_refs()
}

fn assert_shell_refs(command: &str, expected: &[&str]) {
    let refs = shell_refs(command);
    for file in expected {
        assert!(
            refs.contains(&path(Subprocess, Cwd, file)),
            "{command}: {file} missing in {refs:?}"
        );
    }
}

mod a_shell_cd_combination {
    use super::*;

    #[test]
    fn after_a_failed_cd_runs_in_the_directory_before_it() {
        assert_shell_refs(
            "cd build || cd other && python run.py",
            &["other/run.py", "run.py"],
        );
        assert_shell_refs(
            "cd build 2>/dev/null || cd other; python run.py",
            &["other/run.py", "run.py"],
        );
        assert_shell_refs(
            "cd build || true; cd sub && python run.py",
            &["sub/run.py", "run.py"],
        );
        assert_shell_refs("cd a && cd b || python run.py", &["a/run.py", "run.py"]);
        assert_shell_refs(
            "cd a || cd b || cd c; python run.py",
            &["a/run.py", "b/run.py", "c/run.py", "run.py"],
        );
    }

    #[test]
    fn with_each_operator_runs_in_each_combination() {
        for operator in ["&&", "||", ";", "|", "&", "\\n"] {
            assert_shell_refs(
                &format!("cd a {operator} cd b {operator} python run.py"),
                &["a/run.py", "b/run.py", "a/b/run.py", "run.py"],
            );
        }
    }

    #[test]
    fn with_more_than_four_cd_words_gives_an_unbounded_site() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"cd a; cd b; cd c; cd d; cd e; python run.py\", shell=True)\n",
        );
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "run.py")));
        assert!(parsed
            .sites()
            .contains(&(SubprocessUnresolved, Some(PythonSiteClass::Unbounded))));
        assert!(parsed
            .path_refs()
            .contains(&path(Subprocess, Cwd, "a/b/c/d/e/run.py")));
    }
}

mod a_shell_redirection {
    use super::*;

    #[test]
    fn skips_the_word_after_a_bare_operator() {
        for command in [
            "cd > /dev/null examples && python run.py",
            "cd 2> /dev/null examples && python run.py",
            "cd examples>/dev/null && python run.py",
        ] {
            assert_shell_refs(command, &["examples/run.py", "run.py"]);
        }
    }

    #[test]
    fn ends_the_word_before_it() {
        assert_eq!(
            shell_refs("python run.py>out"),
            vec![path(Subprocess, Cwd, "run.py")]
        );
    }

    #[test]
    fn is_not_a_program_word() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"cd examples 2>&1 && cd > /dev/null b &>/dev/null\", shell=True)\n",
        );
        let words = programs(&parsed);
        for word in ["2>&1", ">", "&>/dev/null"] {
            assert!(!words.contains(&word.to_string()), "{word}: {words:?}");
        }
    }
}

mod a_shell_cd_after_a_keyword {
    use super::*;

    #[test]
    fn moves_the_script() {
        for command in [
            "{ cd examples; } && python run.py",
            "if cd examples; then python run.py; fi",
            "! cd examples || python run.py; python run.py",
            "while true; do cd examples; python run.py; done",
        ] {
            assert_shell_refs(command, &["examples/run.py", "run.py"]);
        }
    }

    #[test]
    fn keeps_the_command_words_as_program_words() {
        let parsed = parse(
            "import subprocess\nsubprocess.run(\"if cd examples; then python run.py; fi\", shell=True)\n",
        );
        let words = programs(&parsed);
        for word in ["then", "python", "run.py"] {
            assert!(words.contains(&word.to_string()), "{word}: {words:?}");
        }
    }
}

mod a_command_substitution {
    use super::*;

    #[test]
    fn runs_the_script() {
        for command in ["echo $(python scripts/x.py)", "echo `python scripts/x.py`"] {
            assert_shell_refs(command, &["scripts/x.py"]);
        }
    }
}

mod an_f_string_with_a_file_anchor {
    use super::*;

    const HERE: &str =
        "from pathlib import Path\nimport subprocess, sys\nHERE = Path(__file__).parent\n";

    #[test]
    fn in_a_shell_string_is_recorded() {
        let parsed = parse(&format!(
            "{HERE}subprocess.run(f\"python scripts/x.py {{HERE}}/golden.txt\", shell=True)\n"
        ));
        let refs = parsed.path_refs();
        assert!(
            refs.contains(&path(Subprocess, FileDir, "golden.txt")),
            "{refs:?}"
        );
        assert!(
            refs.contains(&path(Subprocess, Cwd, "scripts/x.py")),
            "{refs:?}"
        );
    }

    #[test]
    fn in_an_argv_list_is_recorded() {
        let parsed = parse(&format!(
            "{HERE}subprocess.run([\"diff\", f\"{{HERE}}/golden.txt\", \"out\"])\n"
        ));
        let refs = parsed.path_refs();
        assert!(
            refs.contains(&path(Subprocess, FileDir, "golden.txt")),
            "{refs:?}"
        );
    }
}

const DATA_SETUP: &str = "import os, subprocess\nHERE = os.path.dirname(os.path.abspath(__file__))\nDATA = os.path.join(HERE, \"golden.txt\")\nSCRIPT = os.path.join(HERE, \"scripts\", \"x.py\")\n";

fn data_refs(call: &str) -> Vec<(PythonPathKind, PythonPathAnchor, String)> {
    parse(&format!("{DATA_SETUP}{call}\n")).path_refs()
}

mod a_computed_redirection_target {
    use super::*;

    #[test]
    fn is_scanned_as_a_path_argument() {
        for call in [
            "subprocess.run(f\"python scripts/x.py < {DATA}\", shell=True)",
            "subprocess.run(f\"python scripts/x.py 0< {DATA}\", shell=True)",
            "subprocess.run(f\"python scripts/x.py <<< {DATA}\", shell=True)",
            "subprocess.run(f\"python scripts/x.py > {DATA}\", shell=True)",
            "subprocess.run(f\"python scripts/x.py 2> {DATA}\", shell=True)",
            "subprocess.run([\"sh\", \"-c\", f\"python scripts/x.py < {DATA}\"])",
            "subprocess.run(f\"cd examples && python run.py < {DATA}\", shell=True)",
            "subprocess.run(f\"python {SCRIPT} < {DATA}\", shell=True)",
        ] {
            let refs = data_refs(call);
            assert!(
                refs.contains(&path(Subprocess, FileDir, "golden.txt")),
                "{call}: {refs:?}"
            );
        }
    }

    #[test]
    fn of_python_stdin_is_the_script() {
        let refs = data_refs("subprocess.run(f\"python - < {SCRIPT}\", shell=True)");
        assert!(
            refs.contains(&path(Subprocess, FileDir, "scripts/x.py")),
            "{refs:?}"
        );
    }
}

mod a_less_than_word_in_an_argv_list {
    use super::*;

    #[test]
    fn is_a_plain_argument() {
        let refs = data_refs("subprocess.run([\"python\", \"scripts/x.py\", \"<\", DATA])");
        assert!(
            refs.contains(&path(Subprocess, FileDir, "golden.txt")),
            "{refs:?}"
        );
    }
}

mod a_command_substitution_after_a_cd {
    use super::*;

    #[test]
    fn runs_in_the_directory_of_its_segment() {
        for command in [
            "cd examples && echo $(python run.py)",
            "cd examples && X=`python run.py`",
            "cd examples && echo \\\"$(python run.py)\\\"",
        ] {
            assert_shell_refs(command, &["examples/run.py", "run.py"]);
        }
    }
}

mod a_single_quote_in_double_quotes {
    use super::*;

    #[test]
    fn does_not_hide_a_substitution() {
        assert_shell_refs(
            "echo \\\"it's $(python scripts/x.py)\\\"",
            &["scripts/x.py"],
        );
    }
}

mod a_cd_after_builtin_or_command {
    use super::*;

    #[test]
    fn moves_the_script() {
        for command in [
            "builtin cd examples && python run.py",
            "command cd examples && python run.py",
        ] {
            assert_shell_refs(command, &["examples/run.py", "run.py"]);
        }
    }
}

mod a_script_word_with_a_substitution {
    use super::*;

    #[test]
    fn gives_an_unbounded_site_and_no_path() {
        for command in [
            "python $(echo run.py)",
            "cd examples && python $(echo run.py)",
        ] {
            let parsed = parse(&format!(
                "import subprocess\nsubprocess.run(\"{command}\", shell=True)\n"
            ));
            let refs = parsed.path_refs();
            assert!(
                !refs.iter().any(|(_, _, file)| file.contains("$(")),
                "{command}: {refs:?}"
            );
            assert!(
                parsed
                    .sites()
                    .contains(&(SubprocessUnresolved, Some(PythonSiteClass::Unbounded))),
                "{command}"
            );
        }
    }
}
