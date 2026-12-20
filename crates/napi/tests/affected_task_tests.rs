use soll_core::vfs::MemoryFs;
use soll_graph::SelectionTask;
use soll_napi::conversions::{selection_task, JsAffectedOptions};
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build() -> SollInner {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/b.ts", "export type T = number;");
    fs.add_file(
        "project/src/a.ts",
        "import type { T } from './b'; export const a: T = 1;",
    );
    fs.add_file("project/src/a.test.ts", "import { a } from './a'; a;");
    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec![
            "project/src/b.ts".to_string(),
            "project/src/a.ts".to_string(),
            "project/src/a.test.ts".to_string(),
        ],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);
    inner
}

fn build_barrel() -> SollInner {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/a.ts", "export const a = 1;");
    fs.add_file("project/src/b.ts", "export const b = 2;");
    fs.add_file(
        "project/src/index.ts",
        "export { a } from './a';\nexport { b } from './b';",
    );
    fs.add_file("project/src/a.test.ts", "import { a } from './index'; a;");
    let files = [
        "project/src/a.ts",
        "project/src/b.ts",
        "project/src/index.ts",
        "project/src/a.test.ts",
    ];
    let input = BuildGraphInput {
        root: "project".to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);
    inner
}

fn paths(result: soll_napi::conversions::JsAffectedResult) -> Vec<String> {
    result.affected_files.into_iter().map(|f| f.path).collect()
}

#[test]
fn napi_affected_task_default_keeps_a_type_only_edge() {
    let inner = build();
    let got = paths(inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::default()));
    assert!(got.contains(&"src/a.test.ts".to_string()), "got: {got:?}");
}

#[test]
fn napi_affected_task_typecheck_keeps_a_type_only_edge() {
    let inner = build();
    let got = paths(inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::Typecheck));
    assert!(got.contains(&"src/a.test.ts".to_string()), "got: {got:?}");
}

#[test]
fn napi_affected_task_test_drops_a_type_only_edge() {
    let inner = build();
    let got = paths(inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::Test));
    assert!(!got.contains(&"src/a.test.ts".to_string()), "got: {got:?}");
    assert!(got.contains(&"src/b.ts".to_string()), "got: {got:?}");
}

#[test]
fn napi_affected_options_default_to_every_edge() {
    assert_eq!(selection_task(None), Ok(SelectionTask::Typecheck));
    let empty = JsAffectedOptions { task: None };
    assert_eq!(selection_task(Some(&empty)), Ok(SelectionTask::Typecheck));
}

#[test]
fn napi_affected_options_name_the_task() {
    let test = JsAffectedOptions {
        task: Some("test".to_string()),
    };
    assert_eq!(selection_task(Some(&test)), Ok(SelectionTask::Test));
    let typecheck = JsAffectedOptions {
        task: Some("typecheck".to_string()),
    };
    assert_eq!(
        selection_task(Some(&typecheck)),
        Ok(SelectionTask::Typecheck)
    );
}

#[test]
fn napi_affected_options_reject_an_unknown_task() {
    let unknown = JsAffectedOptions {
        task: Some("build".to_string()),
    };
    assert!(selection_task(Some(&unknown)).is_err());
}

#[test]
fn napi_affected_test_files_select_a_test_through_a_barrel() {
    let inner = build_barrel();
    let got = paths(inner.get_affected_test_files(&["src/b.ts".to_string()]));
    assert!(got.contains(&"src/a.test.ts".to_string()), "got: {got:?}");
}

#[test]
fn napi_affected_files_with_the_default_task_drop_a_test_behind_a_barrel() {
    let inner = build_barrel();
    let got = paths(inner.get_affected_files(&["src/b.ts".to_string()], SelectionTask::default()));
    assert!(!got.contains(&"src/a.test.ts".to_string()), "got: {got:?}");
}
