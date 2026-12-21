use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn input(root: &str) -> BuildGraphInput {
    BuildGraphInput {
        root: root.to_string(),
        files: vec![format!("{root}/index.ts")],
        base_ref: None,
        config: None,
    }
}

#[test]
fn a_broken_soll_toml_is_an_error_with_the_toml_message() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/soll.toml", "[resolve]\nbogus = 1\n");

    let message = SollInner::build(input("project"), &fs)
        .err()
        .expect("a broken soll.toml is an error");

    assert!(message.contains("soll.toml"), "{message}");
    assert!(message.contains("line 2, column 1"), "{message}");
    assert!(message.contains("unknown field `bogus`"), "{message}");
}

#[test]
fn a_valid_soll_toml_builds() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/soll.toml", "[resolve]\nworkspaces = false\n");

    let (_inner, result) = SollInner::build(input("project"), &fs).expect("the graph builds");

    assert_eq!(result.file_count, 1);
}
