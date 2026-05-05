//! Tests for `SollInner::get_graph`. Use `MemoryFs` so the napi runtime
//! is not required.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, fs);
    inner
}

#[test]
fn get_graph_empty_workspace_returns_empty_vec() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    let entries = inner.get_graph(None, &fs);
    assert!(entries.is_empty(), "expected empty result, got {entries:?}");
}
