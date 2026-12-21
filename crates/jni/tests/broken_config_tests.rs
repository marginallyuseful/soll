use soll_core::vfs::MemoryFs;
use soll_jni::SollJni;

fn broken_project() -> (MemoryFs, Vec<String>) {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/a.ts", "export const a = 1;");
    fs.add_file("project/soll.toml", "[resolve]\nbogus = 1\n");
    (fs, vec!["project/src/a.ts".to_string()])
}

#[test]
fn a_broken_soll_toml_is_an_error_with_the_toml_message() {
    let (fs, files) = broken_project();

    let message = SollJni::build("project", &files, &fs)
        .err()
        .expect("a broken soll.toml is an error");

    assert!(message.contains("soll.toml"), "{message}");
    assert!(message.contains("line 2, column 1"), "{message}");
    assert!(message.contains("unknown field `bogus`"), "{message}");
}

#[test]
fn the_json_wrappers_return_an_error_object() {
    let (fs, files) = broken_project();
    let changed = vec!["project/src/a.ts".to_string()];

    let outputs = [
        soll_jni::build_graph_inner("project", &files, &fs),
        soll_jni::get_affected_files_inner("project", &files, &changed, &fs),
        soll_jni::get_affected_tests_inner("project", &files, &changed, &files, &fs),
    ];

    for output in outputs {
        let value: serde_json::Value = serde_json::from_str(&output).expect("JSON output");
        let message = value["error"].as_str().unwrap_or("");
        assert!(message.contains("unknown field `bogus`"), "{output}");
    }
}
