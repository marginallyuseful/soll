use soll_core::vfs::MemoryFs;
use soll_graph::SelectionTask;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

const READER: &str = "test/reads.test.ts";
const DIRECTORY: &str = "test/fixtures";
const WIDE_FILES: usize = 20;
const READER_SOURCE: &str =
    "import { readdirSync } from \"node:fs\";\n\nreaddirSync(\"./fixtures\");\n";

fn entry(index: usize) -> String {
    format!("{DIRECTORY}/entry-{index:02}.json")
}

fn build() -> SollInner {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", "{ \"name\": \"project\" }");
    fs.add_file("project/src/other.ts", "export const other = 1;");
    fs.add_file(&format!("project/{READER}"), READER_SOURCE);
    let mut files = vec![
        "project/src/other.ts".to_string(),
        format!("project/{READER}"),
    ];
    for index in 0..WIDE_FILES {
        let path = format!("project/{}", entry(index));
        fs.add_file(&path, "{}");
        files.push(path);
    }
    let input = BuildGraphInput {
        root: "project".to_string(),
        files,
        base_ref: None,
        config: None,
    };
    SollInner::build(input, &fs).expect("the graph builds").0
}

fn affected(inner: &SollInner, changed: &str, task: SelectionTask) -> Vec<String> {
    inner
        .get_affected_files(&[changed.to_string()], task)
        .affected_files
        .into_iter()
        .map(|file| file.path)
        .collect()
}

#[test]
fn napi_change_of_a_file_of_a_wide_directory_selects_the_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(7), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

#[test]
fn napi_change_of_a_path_without_a_node_below_a_wide_directory_selects_the_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(WIDE_FILES), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

#[test]
fn napi_change_outside_a_wide_directory_selects_no_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, "src/other.ts", task);
        assert!(!paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
        let paths = affected(&inner, "src/missing.ts", task);
        assert!(!paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}
