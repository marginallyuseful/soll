use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use rustc_hash::FxHashSet;
use soll_core::{Vfs, WorkspaceTopology};
use soll_git_index::GitIndex;
use soll_resolver::tsconfig::extends_targets;
use xxhash_rust::xxh3::Xxh3;

use crate::resolution_stamp::packages_digest;

const PROJECT_CONFIG_NAMES: [&str; 5] = [
    "composer.json",
    "pyproject.toml",
    "setup.cfg",
    "setup.py",
    "hatch.toml",
];

pub(crate) struct RunInputs<'a> {
    pub root: &'a Path,
    pub files: &'a [PathBuf],
    pub relative: &'a [String],
    pub index: Option<&'a GitIndex>,
    pub topology: &'a WorkspaceTopology,
    pub vfs: &'a dyn Vfs,
}

pub(crate) struct InputDigest {
    pub resolution: u64,
    pub graph: u64,
}

pub(crate) fn input_digest(inputs: &RunInputs<'_>) -> InputDigest {
    let mut configs = BTreeSet::new();
    for path in inputs.files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if PROJECT_CONFIG_NAMES.contains(&name) {
            configs.insert(path.clone());
        }
        if name.contains("tsconfig") || name.contains("jsconfig") {
            configs.extend(extends_targets(path, inputs.vfs));
        }
    }
    let resolution = digest_of(inputs, configs.iter());

    let unindexed: Vec<&PathBuf> = match inputs.index {
        Some(index) => {
            let indexed: FxHashSet<&[u8]> =
                index.entries().iter().map(|e| e.path.as_slice()).collect();
            inputs
                .files
                .iter()
                .zip(inputs.relative)
                .filter(|(path, rel)| !indexed.contains(rel.as_bytes()) && !configs.contains(*path))
                .map(|(path, _)| path)
                .collect()
        }
        None => Vec::new(),
    };
    let graph = resolution
        .wrapping_add(digest_of(inputs, unindexed.into_iter()))
        .wrapping_add(packages_digest(inputs.root, inputs.topology));

    InputDigest { resolution, graph }
}

fn digest_of<'p>(inputs: &RunInputs<'_>, paths: impl Iterator<Item = &'p PathBuf>) -> u64 {
    paths
        .collect::<Vec<_>>()
        .par_iter()
        .map(|path| {
            let mut hasher = Xxh3::new();
            let rel = path.strip_prefix(inputs.root).unwrap_or(path);
            hasher.update(rel.to_string_lossy().as_bytes());
            hasher.update(&[0]);
            if let Ok(content) = inputs.vfs.read(path) {
                hasher.update(&[1]);
                hasher.update(&content);
            }
            hasher.digest()
        })
        .reduce(|| 0, u64::wrapping_add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::OsFs;

    fn resolution_digest(root: &Path, files: &[PathBuf]) -> u64 {
        let topology = WorkspaceTopology::empty();
        input_digest(&RunInputs {
            root,
            files,
            relative: &[],
            index: None,
            topology: &topology,
            vfs: &OsFs,
        })
        .resolution
    }

    #[test]
    fn a_project_file_and_an_extended_tsconfig_change_the_resolution_digest() {
        let dir = tempfile::tempdir().expect("temp directory");
        let root = dir.path();
        let write = |name: &str, content: &str| {
            std::fs::write(root.join(name), content).expect("write fixture");
        };
        write("composer.json", r#"{"name":"acme/old"}"#);
        write("tsconfig.json", r#"{"extends":"./base.json"}"#);
        write("base.json", "{}");
        let files = [root.join("composer.json"), root.join("tsconfig.json")];
        let first = resolution_digest(root, &files);

        write("composer.json", r#"{"name":"acme/new"}"#);
        let second = resolution_digest(root, &files);
        write("base.json", r#"{"compilerOptions":{}}"#);
        let third = resolution_digest(root, &files);

        assert_ne!(first, second);
        assert_ne!(second, third);
    }
}
