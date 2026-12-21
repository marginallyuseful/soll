use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_resolver::python::{FollowedFile, FollowedImport, PythonResolution, PythonResolver};
use soll_resolver::python_index::PythonModuleIndex;

const IMPORTER: &str = "plugins/acme/core.py";
const PORTION: &str = "tools/acme/ext.py";
const TOOLS_INIT: &str = "tools/acme/__init__.py";

struct Layout {
    index: PythonModuleIndex,
    roots: Vec<String>,
    contents: MemoryFs,
    records: HashMap<String, FollowedFile>,
}

fn layout(helpers: &[&str], texts: &[(&str, &str)]) -> Layout {
    let mut tracked = vec![
        "plugins/acme/__init__.py",
        IMPORTER,
        "plugins/acme/ext.py",
        "src/other.py",
        TOOLS_INIT,
        PORTION,
    ];
    tracked.extend_from_slice(helpers);
    let mut contents = MemoryFs::new();
    for path in &tracked {
        contents.add_file(path, "");
    }
    for (path, text) in texts {
        contents.add_file(path, text);
    }
    Layout {
        index: PythonModuleIndex::build(&tracked),
        roots: vec![String::new(), "src".to_string()],
        contents,
        records: tracked
            .iter()
            .map(|path| (path.to_string(), importing(Vec::new())))
            .collect(),
    }
}

fn relative_import(module: &str, names: &[&str]) -> FollowedImport {
    FollowedImport {
        level: 1,
        module: module.to_string(),
        names: names.iter().map(|name| name.to_string()).collect(),
    }
}

fn importing(imports: Vec<FollowedImport>) -> FollowedFile {
    FollowedFile {
        imports,
        repository_files: Vec::new(),
        opaque: false,
    }
}

impl Layout {
    fn record(mut self, path: &str, file: FollowedFile) -> Self {
        self.records.insert(path.to_string(), file);
        self
    }

    fn found_paths(&self, resolver: &PythonResolver<'_>) -> BTreeSet<String> {
        match resolver.resolve(IMPORTER, ".", &["ext"]) {
            PythonResolution::Files(files) => files.into_iter().collect(),
            PythonResolution::Compiled { paths, files } => paths.into_iter().chain(files).collect(),
            PythonResolution::Unresolved {
                files, compiled, ..
            } => files.into_iter().chain(compiled).collect(),
            PythonResolution::External { .. } => BTreeSet::new(),
        }
    }

    fn finds_the_portion(&self) -> bool {
        let provider = |path: &str| self.records.get(path).cloned();
        let resolver = PythonResolver::new(&self.index, self.roots.clone().into())
            .reading_files(Path::new(""), &self.contents)
            .with_import_records(&provider);
        self.found_paths(&resolver).contains(PORTION)
    }

    fn finds_the_portion_without_a_provider(&self) -> bool {
        let resolver = PythonResolver::new(&self.index, self.roots.clone().into())
            .reading_files(Path::new(""), &self.contents);
        self.found_paths(&resolver).contains(PORTION)
    }
}

fn chain(length: usize) -> Layout {
    let helpers: Vec<String> = (1..=length)
        .map(|step| format!("tools/acme/_step{step}.py"))
        .collect();
    let helper_paths: Vec<&str> = helpers.iter().map(String::as_str).collect();
    let last = helpers.last().cloned().unwrap_or_default();
    let mut layout = layout(&helper_paths, &[(last.as_str(), "extend_path")])
        .record(TOOLS_INIT, importing(vec![relative_import("_step1", &[])]));
    for step in 1..length {
        layout = layout.record(
            &helpers[step - 1],
            importing(vec![relative_import(&format!("_step{}", step + 1), &[])]),
        );
    }
    layout.record(&last, importing(Vec::new()))
}

#[test]
fn follows_imports_to_a_depth_of_four_and_stops_at_five() {
    assert!(chain(4).finds_the_portion());
    assert!(!chain(5).finds_the_portion());
}

#[test]
fn visited_set_ends_a_cycle() {
    let layout = layout(&["tools/acme/_a.py", "tools/acme/_b.py"], &[])
        .record(TOOLS_INIT, importing(vec![relative_import("_a", &[])]))
        .record(
            "tools/acme/_a.py",
            importing(vec![relative_import("_b", &[])]),
        )
        .record(
            "tools/acme/_b.py",
            importing(vec![relative_import("_a", &[])]),
        );

    assert!(!layout.finds_the_portion());
}

#[test]
fn opaque_file_counts_as_can_extend() {
    let opaque = FollowedFile {
        opaque: true,
        ..importing(Vec::new())
    };
    let layout = layout(&[], &[]).record(TOOLS_INIT, opaque);

    assert!(layout.finds_the_portion());
}

#[test]
fn repository_file_of_the_record_is_followed() {
    let runs_the_helper = FollowedFile {
        repository_files: vec!["tools/acme/_widen.py".to_string()],
        ..importing(Vec::new())
    };
    let layout = layout(
        &["tools/acme/_widen.py"],
        &[("tools/acme/_widen.py", "extend_path")],
    )
    .record(TOOLS_INIT, runs_the_helper)
    .record("tools/acme/_widen.py", importing(Vec::new()));

    assert!(layout.finds_the_portion());
}

#[test]
fn file_without_a_record_counts_as_can_extend() {
    let mut layout = layout(&["tools/acme/_widen.py"], &[])
        .record(TOOLS_INIT, importing(vec![relative_import("_widen", &[])]));
    layout.records.remove("tools/acme/_widen.py");

    assert!(layout.finds_the_portion());
}

#[test]
fn mention_of_extend_path_in_the_text_counts() {
    let layout = layout(&[], &[(TOOLS_INIT, "from pkgutil import extend_path")])
        .record(TOOLS_INIT, importing(Vec::new()));

    assert!(layout.finds_the_portion());
}

#[test]
fn record_without_imports_or_mentions_does_not_extend() {
    let layout = layout(&[], &[(TOOLS_INIT, "X = 0")]).record(TOOLS_INIT, importing(Vec::new()));

    assert!(!layout.finds_the_portion());
}

#[test]
fn no_provider_means_each_package_outside_the_roots_can_extend() {
    let layout = layout(&[], &[(TOOLS_INIT, "X = 0")]);

    assert!(layout.finds_the_portion_without_a_provider());
}
