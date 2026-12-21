use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, fs).expect("the graph builds");
    inner
}

#[test]
fn napi_affected_empty_changed_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");

    let scope = build(&fs, "project", &["project/a.ts"]);
    let result = scope.get_affected_files(&[], soll_graph::SelectionTask::default());
    assert!(result.affected_files.is_empty());
}

#[test]
fn napi_affected_known_file_is_affected() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");

    let scope = build(&fs, "project", &["project/a.ts"]);

    // Changed files must use root-relative paths since FileIds are root-relative.
    let result =
        scope.get_affected_files(&["a.ts".to_string()], soll_graph::SelectionTask::default());
    assert_eq!(result.affected_files.len(), 1);
    assert_eq!(result.affected_files[0].path, "a.ts");
}
