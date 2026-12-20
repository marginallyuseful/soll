//! Decoding of the Python annotation keys to JSON.

use soll_annotations_json::decode_annotations;
use soll_core::annotations::Annotations;
use soll_parser::python::{
    PythonBound, PythonModuleMark, PythonPathAnchor, PythonPathKind, PythonPathRef, PythonSite,
    PythonSiteClass, PythonSiteKind, PythonStringTarget, PythonTestLiteral, PYTHON_MAIN_MODULES,
    PYTHON_PATH_REFS, PYTHON_SESSION_PLUGINS, PYTHON_SITES, PYTHON_STRING_TARGETS,
    PYTHON_TEST_LITERALS,
};

#[test]
fn decode_python_string_targets_to_a_json_array() {
    let mut anns = Annotations::default();
    anns.set(
        &PYTHON_STRING_TARGETS,
        &vec![PythonStringTarget {
            target: "a.b.f".to_string(),
            start: 3,
            end: 10,
        }],
    );

    let map = decode_annotations(&anns);
    assert_eq!(
        map.get(PYTHON_STRING_TARGETS.name),
        Some(&serde_json::json!([{ "target": "a.b.f", "start": 3, "end": 10 }]))
    );
}

#[test]
fn decode_python_test_literals_to_a_json_array() {
    let mut anns = Annotations::default();
    anns.set(
        &PYTHON_TEST_LITERALS,
        &vec![PythonTestLiteral {
            value: "data/a.json".to_string(),
            start: 4,
            end: 17,
        }],
    );

    let map = decode_annotations(&anns);
    assert_eq!(
        map.get(PYTHON_TEST_LITERALS.name),
        Some(&serde_json::json!([{ "value": "data/a.json", "start": 4, "end": 17 }]))
    );
}

#[test]
fn decode_python_main_modules_and_session_plugins_to_json_arrays() {
    let mut anns = Annotations::default();
    let marks = vec![PythonModuleMark {
        module: "pkg.cli".to_string(),
        start: 7,
        end: 30,
    }];
    anns.set(&PYTHON_MAIN_MODULES, &marks);
    anns.set(&PYTHON_SESSION_PLUGINS, &marks);

    let map = decode_annotations(&anns);
    let expected = serde_json::json!([{ "module": "pkg.cli", "start": 7, "end": 30 }]);
    assert_eq!(map.get(PYTHON_MAIN_MODULES.name), Some(&expected));
    assert_eq!(map.get(PYTHON_SESSION_PLUGINS.name), Some(&expected));
}

#[test]
fn decode_python_module_file_anchor_to_a_json_object() {
    let mut anns = Annotations::default();
    anns.set(
        &PYTHON_PATH_REFS,
        &vec![PythonPathRef {
            kind: PythonPathKind::FileRead,
            anchor: PythonPathAnchor::ModuleFile("pkg.mod".to_string()),
            path: "..".to_string(),
            start: 1,
            end: 2,
        }],
    );

    let map = decode_annotations(&anns);
    let value = map.get(PYTHON_PATH_REFS.name).expect("path refs present");
    assert_eq!(
        value[0]["anchor"],
        serde_json::json!({ "ModuleFile": "pkg.mod" })
    );
}

#[test]
fn decode_python_path_refs_to_a_json_array() {
    let mut anns = Annotations::default();
    anns.set(
        &PYTHON_PATH_REFS,
        &vec![PythonPathRef {
            kind: PythonPathKind::FileRead,
            anchor: PythonPathAnchor::FileDir,
            path: "data/a.json".to_string(),
            start: 1,
            end: 2,
        }],
    );

    let map = decode_annotations(&anns);
    let value = map.get(PYTHON_PATH_REFS.name).expect("path refs present");
    assert_eq!(value[0]["kind"], "FileRead");
    assert_eq!(value[0]["anchor"], "FileDir");
    assert_eq!(value[0]["path"], "data/a.json");
}

#[test]
fn decode_python_sites_to_a_json_array() {
    let mut anns = Annotations::default();
    anns.set(
        &PYTHON_SITES,
        &vec![PythonSite {
            kind: PythonSiteKind::ComputedImport,
            class: Some(PythonSiteClass::Bounded(PythonBound::Prefix(
                "pkg.".to_string(),
            ))),
            start: 5,
            end: 9,
            line: 2,
            column: 3,
        }],
    );

    let map = decode_annotations(&anns);
    let value = map.get(PYTHON_SITES.name).expect("sites present");
    assert_eq!(value[0]["kind"], "ComputedImport");
    assert_eq!(
        value[0]["class"],
        serde_json::json!({ "Bounded": { "Prefix": "pkg." } })
    );
    assert_eq!(value[0]["line"], 2);
}
