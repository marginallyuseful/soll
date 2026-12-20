use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::{DiagnosticBag, Interner, MemoryFs, Vfs};
use soll_facts::types::FactsMap;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::builtins::workspace::WorkspaceReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::ImportGraph;

const ROOT: &str = "/project";
const KIT_MANIFEST: &str = "/project/packages/kit/package.json";
const BUILT_MANIFEST: &str = "/project/packages/built/package.json";

struct CountingFs {
    files: MemoryFs,
    reads: Mutex<HashMap<PathBuf, usize>>,
}

impl CountingFs {
    fn with_files(files: &[(&str, &str)]) -> Self {
        let mut memory = MemoryFs::new();
        for (path, content) in files {
            memory.add_file(path, content);
        }
        Self {
            files: memory,
            reads: Mutex::new(HashMap::new()),
        }
    }

    fn reads_of(&self, path: &str) -> usize {
        let reads = self.reads.lock().expect("the read counts");
        reads.get(Path::new(path)).copied().unwrap_or(0)
    }
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let mut reads = self.reads.lock().expect("the read counts");
        *reads.entry(path.to_path_buf()).or_default() += 1;
        self.files.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.files.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.files.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.files.file_size(path)
    }
}

fn topology() -> WorkspaceTopology {
    WorkspaceTopology::new(
        PathBuf::from(ROOT),
        vec![
            WorkspacePackage {
                name: "@acme/kit".to_string(),
                path: PathBuf::from("/project/packages/kit"),
                main_entry: None,
                source_entry: None,
            },
            WorkspacePackage {
                name: "@acme/built".to_string(),
                path: PathBuf::from("/project/packages/built"),
                main_entry: Some("./dist/index.js".to_string()),
                source_entry: Some("./dist/index.d.ts".to_string()),
            },
        ],
    )
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

fn resolve_each(
    reducer: &WorkspaceReducer,
    reducer_cache: &mut ReducerCache,
    fs: &CountingFs,
    specifiers: &[&str],
) -> Vec<String> {
    let mut graph = ImportGraph::new();
    let facts = FactsMap::default();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let topology = topology();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: fs,
        root: Path::new(ROOT),
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache,
    };
    let resolutions: Vec<SpecifierResolution> = specifiers
        .iter()
        .map(|specifier| {
            reducer.resolve_specifier(specifier, Path::new("/project/apps/web/main.vue"), &mut ctx)
        })
        .collect();
    resolutions
        .into_iter()
        .map(|resolution| match resolution {
            SpecifierResolution::Resolved { file_id } => file_id.resolve(&interner).to_owned(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn workspace_manifest_reads_one_read_serves_each_subpath_import_of_a_package() {
    let fs = CountingFs::with_files(&[
        (
            KIT_MANIFEST,
            r#"{ "name": "@acme/kit", "exports": { "./*": "./src/*.ts" } }"#,
        ),
        ("/project/packages/kit/src/a.ts", ""),
        ("/project/packages/kit/src/b.ts", ""),
        ("/project/packages/kit/src/c.ts", ""),
    ]);

    let resolved = resolve_each(
        &WorkspaceReducer::new(),
        &mut ReducerCache::new(),
        &fs,
        &[
            "@acme/kit/a",
            "@acme/kit/b",
            "@acme/kit/c",
            "@acme/kit/gone",
        ],
    );

    assert_eq!(
        resolved,
        [
            "packages/kit/src/a.ts",
            "packages/kit/src/b.ts",
            "packages/kit/src/c.ts",
            "Skip"
        ]
    );
    assert_eq!(fs.reads_of(KIT_MANIFEST), 1);
}

#[test]
fn workspace_manifest_reads_one_read_serves_each_root_import_of_a_package_without_its_build() {
    let fs = CountingFs::with_files(&[
        (
            BUILT_MANIFEST,
            r#"{ "name": "@acme/built", "main": "./dist/index.js", "types": "./dist/index.d.ts" }"#,
        ),
        ("/project/packages/built/src/index.ts", ""),
    ]);

    let resolved = resolve_each(
        &WorkspaceReducer::new(),
        &mut ReducerCache::new(),
        &fs,
        &["@acme/built", "@acme/built", "@acme/built"],
    );

    assert_eq!(resolved, ["packages/built/src/index.ts"; 3]);
    assert_eq!(fs.reads_of(BUILT_MANIFEST), 1);
}

#[test]
fn workspace_manifest_reads_a_new_reducer_reads_a_changed_manifest_again() {
    let files_with_exports_to = |directory: &str| {
        let manifest =
            format!(r#"{{ "name": "@acme/kit", "exports": {{ "./*": "./{directory}/*.ts" }} }}"#);
        CountingFs::with_files(&[
            (KIT_MANIFEST, manifest.as_str()),
            ("/project/packages/kit/src/a.ts", ""),
            ("/project/packages/kit/lib/a.ts", ""),
        ])
    };
    let mut reducer_cache = ReducerCache::new();

    let first_build = resolve_each(
        &WorkspaceReducer::new(),
        &mut reducer_cache,
        &files_with_exports_to("src"),
        &["@acme/kit/a"],
    );
    let second_build = resolve_each(
        &WorkspaceReducer::new(),
        &mut reducer_cache,
        &files_with_exports_to("lib"),
        &["@acme/kit/a"],
    );

    assert_eq!(first_build, ["packages/kit/src/a.ts"]);
    assert_eq!(second_build, ["packages/kit/lib/a.ts"]);
}

fn imports_of_the_main_file_from_a_pipeline_build(
    exports_directory: &str,
    reducer_cache: &mut ReducerCache,
) -> Vec<String> {
    let manifest = format!(
        r#"{{ "name": "@acme/kit", "exports": {{ "./*": "./{exports_directory}/*.ts" }} }}"#
    );
    let dir = tempfile::TempDir::new().expect("create the root directory");
    let root = dir.path().canonicalize().expect("canonical root");
    let kit_dir = root.join("packages/kit");
    std::fs::create_dir_all(&kit_dir).expect("create the package directory");
    let main_file = root.join("apps/web/main.ts");
    let kit_files = [kit_dir.join("src/a.ts"), kit_dir.join("lib/a.ts")];
    let mut fs = MemoryFs::new();
    fs.add_file(path_str(&kit_dir.join("package.json")), &manifest);
    fs.add_file(path_str(&main_file), r#"import { a } from "@acme/kit/a";"#);
    for kit_file in &kit_files {
        fs.add_file(path_str(kit_file), "export const a = 1;");
    }
    let files: Vec<PathBuf> = std::iter::once(main_file.clone())
        .chain(kit_files.iter().cloned())
        .collect();
    let topology = WorkspaceTopology::new(
        root.clone(),
        vec![WorkspacePackage {
            name: "@acme/kit".to_string(),
            path: kit_dir,
            main_entry: None,
            source_entry: None,
        }],
    );
    let input = PipelineInput {
        files: &files,
        root: &root,
        topology: &topology,
        vfs: &fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let (result, _timing) = FactsPipelineBuilder::new().build(&input, reducer_cache);

    result
        .graph
        .edge_arena()
        .iter()
        .filter(|edge| edge.from.resolve(&result.interner) == "apps/web/main.ts")
        .map(|edge| edge.to.resolve(&result.interner).to_owned())
        .collect()
}

#[test]
fn workspace_manifest_reads_a_second_pipeline_build_reads_a_changed_manifest_again() {
    let mut reducer_cache = ReducerCache::new();

    let first_build = imports_of_the_main_file_from_a_pipeline_build("src", &mut reducer_cache);
    let second_build = imports_of_the_main_file_from_a_pipeline_build("lib", &mut reducer_cache);

    assert_eq!(first_build, ["packages/kit/src/a.ts"]);
    assert_eq!(second_build, ["packages/kit/lib/a.ts"]);
}
