//! Reads through the importlib.resources files() traversal API give path records and sites.

mod python_support;

use python_support::parse;
use soll_parser::python::{
    PythonPathAnchor, PythonPathBase, PythonPathKind, PythonSiteClass, PythonSiteKind,
};

use PythonPathAnchor::{FileDir, ImportedNameFile, ModuleFile};
use PythonPathKind::FileRead;

type PathRef = (PythonPathKind, PythonPathAnchor, String);

const IMPORTS: &str = "from importlib.resources import files, as_file\n";

fn read(anchor: PythonPathAnchor, path: &str) -> PathRef {
    (FileRead, anchor, path.to_string())
}

fn package_read(path: &str) -> PathRef {
    read(ModuleFile("pkg".to_string()), path)
}

fn refs(body: &str) -> Vec<PathRef> {
    parse(&format!("{IMPORTS}{body}")).path_refs()
}

fn param(function: &str, parameter: &str, prefix: Option<PythonPathBase>) -> PythonSiteClass {
    PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix,
    }
}

fn package_prefix(path: &str) -> PythonPathBase {
    PythonPathBase {
        anchor: ModuleFile("pkg".to_string()),
        path: path.to_string(),
    }
}

mod traversal_forms {
    use super::*;

    #[test]
    fn joinpath_with_many_parts_and_the_division_operator_give_the_same_file() {
        let bodies = [
            "files(\"pkg\").joinpath(\"a\", \"b.json\").read_text()\n",
            "files(\"pkg\").joinpath(\"a\").joinpath(\"b.json\").read_text()\n",
            "files(\"pkg\").joinpath(\"a/b.json\").read_text()\n",
            "(files(\"pkg\") / \"a\" / \"b.json\").read_text()\n",
            "(files(\"pkg\").joinpath(\"a\") / \"b.json\").read_text()\n",
        ];
        for body in bodies {
            assert_eq!(refs(body), vec![package_read("../a/b.json")], "{body}");
        }
    }

    #[test]
    fn each_reader_method_of_a_traversal_gives_a_file_read() {
        let bodies = [
            "files(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "files(\"pkg\").joinpath(\"d.txt\").read_bytes()\n",
            "files(\"pkg\").joinpath(\"d.txt\").open()\n",
            "files(\"pkg\").joinpath(\"d.txt\").open(\"rb\")\n",
        ];
        for body in bodies {
            assert_eq!(refs(body), vec![package_read("../d.txt")], "{body}");
        }
    }

    #[test]
    fn iterdir_of_a_traversal_reads_the_directory() {
        let parsed = parse(&format!(
            "{IMPORTS}for entry in (files(\"pkg\") / \"a\").iterdir():\n    pass\n"
        ));
        assert_eq!(parsed.path_refs(), vec![package_read("../a")]);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ModuleScan]);
    }

    #[test]
    fn as_file_of_a_traversal_reads_the_file() {
        let bodies = [
            "as_file(files(\"pkg\") / \"d.txt\")\n",
            "with as_file(files(\"pkg\") / \"d.txt\") as path:\n    pass\n",
        ];
        for body in bodies {
            assert_eq!(refs(body), vec![package_read("../d.txt")], "{body}");
        }
    }

    #[test]
    fn the_extracted_path_of_as_file_reads_the_same_file() {
        let body = "with as_file(files(\"pkg\") / \"d.txt\") as path:\n    path.read_text()\n";
        let records = refs(body);
        assert!(!records.is_empty());
        assert!(records
            .iter()
            .all(|record| *record == package_read("../d.txt")));
    }

    #[test]
    fn a_traversal_as_the_argument_of_another_reader_gives_a_file_read() {
        let bodies = [
            "open(files(\"pkg\") / \"d.txt\")\n",
            "open(files(\"pkg\").joinpath(\"d.txt\"))\n",
            "from pathlib import Path\nPath(files(\"pkg\") / \"d.txt\").read_text()\n",
        ];
        for body in bodies {
            assert_eq!(refs(body), vec![package_read("../d.txt")], "{body}");
        }
    }

    #[test]
    fn a_traversal_with_an_absolute_part_gives_no_record() {
        assert!(refs("(files(\"pkg\") / \"/etc/x\").read_text()\n").is_empty());
    }
}

mod package_argument {
    use super::*;

    #[test]
    fn the_module_aliases_of_importlib_resources_are_matched() {
        let sources = [
            "from importlib.resources import files\nfiles(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "import importlib.resources as r\nr.files(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "import importlib.resources\nimportlib.resources.files(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "from importlib import resources\nresources.files(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "import importlib_resources\nimportlib_resources.files(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "from importlib_resources import files as f\nf(\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "from importlib.resources import files\nfiles(anchor=\"pkg\").joinpath(\"d.txt\").read_text()\n",
            "from importlib.resources import files\nfiles(package=\"pkg\").joinpath(\"d.txt\").read_text()\n",
        ];
        for source in sources {
            assert_eq!(
                parse(source).path_refs(),
                vec![package_read("../d.txt")],
                "{source}"
            );
        }
    }

    #[test]
    fn the_current_package_is_the_file_directory() {
        for current in ["__package__", "__name__"] {
            let body = format!("files({current}).joinpath(\"d.txt\").read_text()\n");
            assert_eq!(refs(&body), vec![read(FileDir, "d.txt")], "{body}");
        }
    }

    #[test]
    fn a_module_object_is_the_directory_of_its_file() {
        let sources = [
            "import pkg\nfrom importlib.resources import files\nfiles(pkg).joinpath(\"d.txt\").read_text()\n",
            "from a import b\nfrom importlib.resources import files\nfiles(b).joinpath(\"d.txt\").read_text()\n",
        ];
        let expected = [
            package_read("../d.txt"),
            read(ImportedNameFile("a.b".into()), "../d.txt"),
        ];
        for (source, expected) in sources.iter().zip(expected) {
            assert_eq!(parse(source).path_refs(), vec![expected], "{source}");
        }
    }

    #[test]
    fn a_local_function_named_files_gives_no_record() {
        let parsed = parse("files(\"pkg\").joinpath(\"d.txt\").read_text()\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.imports().is_empty());
    }
}

mod bound_traversals {
    use super::*;

    #[test]
    fn a_name_bound_to_a_traversal_is_followed() {
        let body = "ROOT = files(\"pkg\")\nDATA = ROOT / \"a\"\ndef load():\n    return DATA.joinpath(\"b.json\").read_text()\n";
        assert_eq!(refs(body), vec![package_read("../a/b.json")]);
    }

    #[test]
    fn a_helper_that_returns_a_traversal_is_followed() {
        let body = "def data(name):\n    return files(\"pkg\") / \"a\" / name\ndata(\"b.json\").read_text()\n";
        assert_eq!(refs(body), vec![package_read("../a/b.json")]);
    }

    #[test]
    fn a_tuple_of_traversals_is_followed() {
        let body = "FIRST, SECOND = files(\"pkg\") / \"a.txt\", files(\"pkg\") / \"b.txt\"\nSECOND.read_text()\n";
        assert_eq!(refs(body), vec![package_read("../b.txt")]);
    }
}

mod computed_parts {
    use super::*;

    #[test]
    fn a_computed_joinpath_part_gives_a_reader_site_with_the_class_of_the_operand() {
        let body = "def load(name):\n    return files(\"pkg\").joinpath(\"a\", name).read_text()\n";
        let parsed = parse(&format!("{IMPORTS}{body}"));
        assert!(parsed.path_refs().is_empty());
        assert_eq!(
            parsed.sites(),
            vec![(
                PythonSiteKind::ReaderUnresolved,
                Some(param("load", "name", Some(package_prefix("../a"))))
            )]
        );
    }

    #[test]
    fn a_computed_division_part_gives_a_reader_site_with_the_class_of_the_operand() {
        let body = "def load(name):\n    return (files(\"pkg\") / name).open()\n";
        let parsed = parse(&format!("{IMPORTS}{body}"));
        assert_eq!(
            parsed.sites(),
            vec![(
                PythonSiteKind::ReaderUnresolved,
                Some(param("load", "name", Some(package_prefix(".."))))
            )]
        );
    }

    #[test]
    fn a_computed_package_gives_a_reader_site_and_an_import_site() {
        let body =
            "def load(package):\n    return files(package).joinpath(\"d.txt\").read_text()\n";
        let parsed = parse(&format!("{IMPORTS}{body}"));
        assert!(parsed.path_refs().is_empty());
        let sites = parsed.sites();
        assert_eq!(sites.len(), 2, "{sites:?}");
        assert!(sites.contains(&(
            PythonSiteKind::ReaderUnresolved,
            Some(param("load", "package", None))
        )));
        assert!(sites.contains(&(
            PythonSiteKind::ComputedImport,
            Some(param("load", "package", None))
        )));
    }

    #[test]
    fn a_computed_package_with_open_and_iterdir_gives_a_reader_site() {
        let bodies = [
            "def load(package):\n    return files(package).joinpath(\"d.txt\").open()\n",
            "def load(package):\n    return files(package).iterdir()\n",
            "def load(package):\n    return as_file(files(package) / \"d.txt\")\n",
        ];
        for body in bodies {
            let parsed = parse(&format!("{IMPORTS}{body}"));
            assert!(
                parsed.sites().contains(&(
                    PythonSiteKind::ReaderUnresolved,
                    Some(param("load", "package", None))
                )),
                "{body}: {:?}",
                parsed.sites()
            );
        }
    }

    #[test]
    fn a_traversal_name_with_a_computed_part_gives_a_reader_site() {
        let body =
            "def load(name):\n    target = files(\"pkg\") / name\n    return target.read_text()\n";
        let parsed = parse(&format!("{IMPORTS}{body}"));
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            Some(param("load", "name", Some(package_prefix(".."))))
        );
    }
}
