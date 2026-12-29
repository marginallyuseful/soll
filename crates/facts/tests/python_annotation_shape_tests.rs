use std::fmt::Debug;

use serde::{de::DeserializeOwned, Serialize};
use soll_core::annotations::{AnnotationKey, Annotations, OrderedPayload, TypeTag};
use soll_parser::python::{
    PythonBound, PythonModuleMark, PythonPathAnchor, PythonPathBase, PythonPathKind, PythonPathRef,
    PythonSite, PythonSiteClass, PythonSiteKind, PythonStringTarget, PythonTestLiteral,
    PYTHON_MAIN_MODULES, PYTHON_PATH_REFS, PYTHON_SITES, PYTHON_STRING_TARGETS,
    PYTHON_TEST_LITERALS,
};
use soll_store::types::CACHE_SCHEMA_VERSION;

const PINNED_SCHEMA_VERSION: u32 = 118;

const SHAPE_CHANGED: &str =
    "the stored shape changed: bump CACHE_SCHEMA_VERSION in crates/store/src/types.rs and update the golden";

const STRING_TARGETS_BYTES: &str = "1a010c706b672e6d6f642e6e616d650309";
const PATH_REFS_BYTES: &str = "1b05000006646174612f310a0f010106646174612f321419020207706b672e6d6f6406646174612f331e23030308706b672e6e616d6506646174612f34282d040006646174612f353237";
const SITES_BYTES: &str = "1c0a0001000003707265646b01020101000106616e63686f72c801cf0102030201000202036f6e650374776fac02b3020304030101046c6f6164046e616d6501010462617365900397030405040101046c6f6164046e616d6500f403fb030506050102d804df04060706010304746578740772657175657374bc05c30507080700a006a7060809080084078b07090a0900e807ef070a0b";
const TEST_LITERALS_BYTES: &str = "1d010d646174612f66696c652e7478740411";
const MAIN_MODULES_BYTES: &str = "1e0108706b672e6d61696e0519";
const DIRECTORY_DEPENDENCIES_BYTES: &str = "1f0204646174610b646174612f6e6573746564";

const PYTHON_DIRECTORY_DEPENDENCIES: AnnotationKey<Vec<String>> = AnnotationKey::new(
    "python.directory_dependencies",
    TypeTag::PythonDirectoryDependencies,
);

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn stored_hex<T: Serialize + OrderedPayload>(key: &AnnotationKey<T>, value: &T) -> String {
    let mut annotations = Annotations::new();
    annotations.set(key, value);
    to_hex(&annotations.raw_entries()[0].value)
}

fn assert_shape<T: Serialize + OrderedPayload + DeserializeOwned + Debug + PartialEq>(
    key: &AnnotationKey<T>,
    value: &T,
    golden_bytes: &str,
) {
    assert_eq!(stored_hex(key, value), golden_bytes, "{SHAPE_CHANGED}");
    let mut annotations = Annotations::new();
    annotations.set(key, value);
    assert_eq!(
        annotations.get(key).as_ref(),
        Some(value),
        "{SHAPE_CHANGED}"
    );
}

fn path_refs() -> Vec<PythonPathRef> {
    [
        (PythonPathKind::FileRead, PythonPathAnchor::FileDir),
        (PythonPathKind::Subprocess, PythonPathAnchor::Cwd),
        (
            PythonPathKind::SpecFromFileLocation,
            PythonPathAnchor::ModuleFile("pkg.mod".to_string()),
        ),
        (
            PythonPathKind::Runpy,
            PythonPathAnchor::ImportedNameFile("pkg.name".to_string()),
        ),
        (PythonPathKind::SysPathInsert, PythonPathAnchor::FileDir),
    ]
    .into_iter()
    .zip(1u32..)
    .map(|((kind, anchor), index)| PythonPathRef {
        kind,
        anchor,
        path: format!("data/{index}"),
        start: index * 10,
        end: index * 10 + 5,
    })
    .collect()
}

fn sites() -> Vec<PythonSite> {
    let prefix = PythonPathBase {
        anchor: PythonPathAnchor::Cwd,
        path: "base".to_string(),
    };
    let classes = [
        Some(PythonSiteClass::Bounded(PythonBound::Prefix(
            "pre".to_string(),
        ))),
        Some(PythonSiteClass::Bounded(PythonBound::Anchor(
            "anchor".to_string(),
        ))),
        Some(PythonSiteClass::Bounded(PythonBound::Table(vec![
            "one".to_string(),
            "two".to_string(),
        ]))),
        Some(PythonSiteClass::Param {
            function: "load".to_string(),
            parameter: "name".to_string(),
            prefix: Some(prefix),
        }),
        Some(PythonSiteClass::Param {
            function: "load".to_string(),
            parameter: "name".to_string(),
            prefix: None,
        }),
        Some(PythonSiteClass::Unbounded),
        Some(PythonSiteClass::FixtureParam {
            function: "text".to_string(),
            parameter: "request".to_string(),
        }),
        None,
        None,
        None,
    ];
    let kinds = [
        PythonSiteKind::ComputedImport,
        PythonSiteKind::ComputedTarget,
        PythonSiteKind::ComputedPath,
        PythonSiteKind::ExecOrEval,
        PythonSiteKind::ModuleScan,
        PythonSiteKind::SysPathEdit,
        PythonSiteKind::SysModulesWrite,
        PythonSiteKind::ReaderUnresolved,
        PythonSiteKind::SubprocessUnresolved,
        PythonSiteKind::ComputedMainModule,
    ];
    kinds
        .into_iter()
        .zip(classes)
        .zip(1u32..)
        .map(|((kind, class), index)| PythonSite {
            kind,
            class,
            start: index * 100,
            end: index * 100 + 7,
            line: index,
            column: index + 1,
        })
        .collect()
}

#[test]
fn schema_version_matches_the_pinned_version() {
    assert_eq!(
        CACHE_SCHEMA_VERSION, PINNED_SCHEMA_VERSION,
        "{SHAPE_CHANGED}"
    );
}

#[test]
fn string_target_shape_matches_the_golden() {
    let value = vec![PythonStringTarget {
        target: "pkg.mod.name".to_string(),
        start: 3,
        end: 9,
    }];
    assert_shape(&PYTHON_STRING_TARGETS, &value, STRING_TARGETS_BYTES);
}

#[test]
fn path_ref_shape_matches_the_golden() {
    assert_shape(&PYTHON_PATH_REFS, &path_refs(), PATH_REFS_BYTES);
}

#[test]
fn site_shape_matches_the_golden() {
    assert_shape(&PYTHON_SITES, &sites(), SITES_BYTES);
}

#[test]
fn test_literal_shape_matches_the_golden() {
    let value = vec![PythonTestLiteral {
        value: "data/file.txt".to_string(),
        start: 4,
        end: 17,
    }];
    assert_shape(&PYTHON_TEST_LITERALS, &value, TEST_LITERALS_BYTES);
}

#[test]
fn module_mark_shape_matches_the_golden() {
    let value = vec![PythonModuleMark {
        module: "pkg.main".to_string(),
        start: 5,
        end: 25,
    }];
    assert_shape(&PYTHON_MAIN_MODULES, &value, MAIN_MODULES_BYTES);
}

#[test]
fn directory_dependency_shape_matches_the_golden() {
    let value = vec!["data".to_string(), "data/nested".to_string()];
    assert_shape(
        &PYTHON_DIRECTORY_DEPENDENCIES,
        &value,
        DIRECTORY_DEPENDENCIES_BYTES,
    );
}
