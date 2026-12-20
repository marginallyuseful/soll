//! Subprocess argv lists whose program word is a repository file or a literal shutil.which lookup.

mod python_support;

use python_support::{parse, parse_test_module, Parsed};
use soll_parser::python::{PythonPathKind, PythonSiteClass, PythonSiteKind, PYTHON_PROGRAMS};

fn program_words(parsed: &Parsed) -> Vec<String> {
    parsed
        .file
        .annotations
        .get(&PYTHON_PROGRAMS)
        .unwrap_or_default()
        .into_iter()
        .map(|word| word.value)
        .collect()
}

fn subprocess_refs(parsed: &Parsed) -> Vec<String> {
    parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, _, _)| *kind == PythonPathKind::Subprocess)
        .map(|(_, _, path)| path)
        .collect()
}

fn subprocess_sites(parsed: &Parsed) -> Vec<Option<PythonSiteClass>> {
    parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == PythonSiteKind::SubprocessUnresolved)
        .map(|(_, class)| class)
        .collect()
}

mod repository_programs {
    use super::*;

    #[test]
    fn program_from_a_repository_path_is_a_script_reference() {
        let parsed = parse("import subprocess\nfrom pathlib import Path\nPLATFORM = Path(__file__).parents[2] / \"platform\"\nsubprocess.run([PLATFORM / \"run\", \"--check\"])\n");
        assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
        assert_eq!(
            subprocess_refs(&parsed),
            vec!["../../platform/run".to_string()]
        );
    }

    #[test]
    fn program_below_a_temporary_directory_is_neither_reference_nor_site() {
        let parsed = parse_test_module("import subprocess\ndef test_x(tmp_path):\n    subprocess.run([tmp_path / \"tool\", \"--check\"])\n");
        assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
        assert!(subprocess_refs(&parsed).is_empty());
    }

    #[test]
    fn program_from_an_environment_path_stays_unbounded() {
        let parsed = parse("import os, subprocess\nfrom pathlib import Path\nHELPER = Path(os.environ[\"TOOL\"])\nsubprocess.run([str(HELPER), \"x\"])\n");
        assert_eq!(
            subprocess_sites(&parsed),
            vec![Some(PythonSiteClass::Unbounded)]
        );
    }

    #[test]
    fn program_word_from_the_environment_stays_unbounded() {
        let parsed =
            parse("import os, subprocess\nsubprocess.run([os.environ[\"TOOL\"], \"--check\"])\n");
        assert_eq!(
            subprocess_sites(&parsed),
            vec![Some(PythonSiteClass::Unbounded)]
        );
    }
}

mod which_lookups {
    use super::*;

    #[test]
    fn literal_which_lookup_is_the_program_word() {
        let parsed = parse("import shutil, subprocess\nfrom pathlib import Path\nSCRIPT = Path(__file__).parent / \"build.js\"\nsubprocess.run([shutil.which(\"node\"), SCRIPT])\n");
        assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
        assert!(program_words(&parsed).contains(&"node".to_string()));
    }

    #[test]
    fn computed_which_lookup_stays_unbounded() {
        let parsed = parse(
            "import shutil, subprocess\nsubprocess.run([shutil.which(compute()), \"--check\"])\n",
        );
        assert_eq!(
            subprocess_sites(&parsed),
            vec![Some(PythonSiteClass::Unbounded)]
        );
    }

    #[test]
    fn computed_script_of_a_python_command_stays_unbounded() {
        let parsed = parse("import subprocess\nsubprocess.run([\"python\", compute()])\n");
        assert_eq!(
            subprocess_sites(&parsed),
            vec![Some(PythonSiteClass::Unbounded)]
        );
    }

    #[test]
    fn computed_script_of_a_which_python_command_stays_unbounded() {
        let parsed = parse(
            "import shutil, subprocess\nsubprocess.run([shutil.which(\"python\"), compute()])\n",
        );
        assert_eq!(
            subprocess_sites(&parsed),
            vec![Some(PythonSiteClass::Unbounded)]
        );
    }
}
