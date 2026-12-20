use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use soll_core::{MemoryFs, Vfs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

struct CountingFs {
    inner: MemoryFs,
    tsconfig_reads: AtomicUsize,
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if path.ends_with("tsconfig.json") {
            self.tsconfig_reads.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

fn tsconfig_reads_for_importer_directories(directories: usize) -> usize {
    let mut inner = MemoryFs::new();
    inner.add_file("/p/tsconfig.json", "{\"compilerOptions\":{}}");
    let mut files = Vec::new();
    for index in 0..directories {
        let importer = format!("/p/src/d{index}/a.ts");
        let target = format!("/p/src/d{index}/b.ts");
        inner.add_file(
            &importer,
            "import { type T } from './b'; export const a = 1;",
        );
        inner.add_file(&target, "export type T = number;");
        files.push(PathBuf::from(importer));
        files.push(PathBuf::from(target));
    }
    let fs = CountingFs {
        inner,
        tsconfig_reads: AtomicUsize::new(0),
    };
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    fs.tsconfig_reads.load(Ordering::SeqCst)
}

#[test]
fn inline_type_import_check_reads_a_tsconfig_once_for_all_directories() {
    let few = tsconfig_reads_for_importer_directories(3);
    let many = tsconfig_reads_for_importer_directories(30);
    assert!(few >= 1, "the inline type import check read no tsconfig");
    assert_eq!(many, few, "tsconfig reads grew from {few} to {many}");
}
