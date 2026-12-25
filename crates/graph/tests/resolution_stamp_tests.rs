use std::io;
use std::path::{Path, PathBuf};

use soll_core::{MemoryFs, Vfs, WorkspaceTopology};
use soll_facts::types::FactsMap;
use soll_graph::resolution_stamp::{resolution_stamp, StampInputs};

const CONFIG_COUNT: usize = 40;

struct PanicOnRead<'a> {
    inner: &'a MemoryFs,
    poisoned: PathBuf,
}

impl Vfs for PanicOnRead<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.inner.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        assert_ne!(path, self.poisoned, "read failure injected by the test");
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

fn config_paths() -> Vec<PathBuf> {
    (0..CONFIG_COUNT)
        .map(|i| PathBuf::from(format!("/p/pkg{i}/package.json")))
        .collect()
}

fn workspace(edited: Option<usize>) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (i, path) in config_paths().iter().enumerate() {
        let version = if edited == Some(i) { "2" } else { "1" };
        fs.add_file(
            path.to_str().unwrap(),
            &format!("{{\"name\":\"pkg{i}\",\"version\":\"{version}\"}}"),
        );
    }
    fs
}

fn stamp_with(vfs: &dyn Vfs) -> [u8; 8] {
    let topology = WorkspaceTopology::empty();
    let files = config_paths();
    let facts = FactsMap::new();
    resolution_stamp(&StampInputs {
        input_digest: 0,
        root: Path::new("/p"),
        files: &files,
        file_set: None,
        topology: &topology,
        facts: &facts,
        vfs,
        reducer_names: &[],
        source_hash: None,
    })
}

#[test]
fn stamp_is_stable_and_follows_the_content_of_any_config_file() {
    let base = stamp_with(&workspace(None));
    assert_eq!(base, stamp_with(&workspace(None)));
    for edited in [0, CONFIG_COUNT / 2, CONFIG_COUNT - 1] {
        assert_ne!(base, stamp_with(&workspace(Some(edited))), "edit {edited}");
    }
}

#[test]
#[should_panic(expected = "read failure injected by the test")]
fn a_panic_while_hashing_a_config_file_reaches_the_caller() {
    let fs = workspace(None);
    let vfs = PanicOnRead {
        inner: &fs,
        poisoned: PathBuf::from("/p/pkg25/package.json"),
    };
    stamp_with(&vfs);
}
