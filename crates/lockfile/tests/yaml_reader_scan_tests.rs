use std::fs;
use std::path::{Path, PathBuf};

const READER_MODULE: &str = "yaml.rs";
const SINGLE_DOCUMENT_CALLS: [&str; 3] = [
    "serde_yaml::from_str",
    "serde_yaml::from_slice",
    "serde_yaml::from_reader",
];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn single_document_calls(source: &str) -> Vec<(usize, String)> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| SINGLE_DOCUMENT_CALLS.iter().any(|call| line.contains(call)))
        .map(|(index, line)| (index + 1, line.trim().to_string()))
        .collect()
}

#[test]
fn detector_flags_each_single_document_call() {
    let source = "fn a() {\n    serde_yaml::from_str::<Value>(s);\n    serde_yaml::from_slice(b);\n    serde_yaml::from_reader(r);\n}\n";
    let lines: Vec<usize> = single_document_calls(source)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(lines, [2, 3, 4]);
}

#[test]
fn detector_ignores_the_multi_document_deserializer_and_comments() {
    let source = "fn a() {\n    serde_yaml::Deserializer::from_str(s);\n    // serde_yaml::from_str(s)\n    serde_yaml::from_value(v);\n}\n";
    assert!(single_document_calls(source).is_empty());
}

#[test]
fn lockfile_yaml_goes_through_the_multi_document_reader() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    rust_sources(&src, &mut sources);
    assert!(sources.len() > 10, "found only {} sources", sources.len());

    let mut violations = Vec::new();
    for path in sources {
        if path.file_name().is_some_and(|name| name == READER_MODULE) {
            continue;
        }
        let relative = path
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(&path).unwrap();
        for (line, text) in single_document_calls(&source) {
            violations.push(format!("crates/lockfile/src/{relative}:{line}: {text}"));
        }
    }

    assert!(
        violations.is_empty(),
        "read lockfile YAML with soll_lockfile::yaml::read_documents:\n{}",
        violations.join("\n")
    );
}
