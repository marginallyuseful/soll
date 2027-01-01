//! The files that read a directory as a whole.

use std::collections::{HashMap, HashSet};

use soll_core::{FileId, Interner};

use crate::affected::{AffectedSet, SelectionTask};
use crate::reducer::builtins::python::PYTHON_DIRECTORY_DEPENDENCIES;
use crate::reducer::builtins::read_inputs::{
    READ_INPUT_CHECKER_DIRECTORIES, READ_INPUT_DIRECTORY_DEPENDENCIES,
};
use crate::reducer::builtins::rust_include_edges::RUST_DIRECTORY_DEPENDENCIES;
use crate::types::ImportGraph;
use soll_facts::custom::read_inputs::{TEST_RUNTIME_KINDS, TYPE_CHECKER};

/// The files that read a directory as a whole, by directory.
/// The Python reducer, the read-inputs reducer and the Rust include reducer record such a directory as an annotation
/// instead of one edge for each file below it.
pub struct DirectoryDependents {
    readers_by_directory: HashMap<String, Vec<FileId>>,
    scanners_by_directory: HashMap<String, Vec<FileId>>,
    checkers: HashSet<FileId>,
}

impl DirectoryDependents {
    /// Collects the directory dependencies of each graph node once.
    pub fn of(graph: &ImportGraph) -> Self {
        let mut readers_by_directory: HashMap<String, Vec<FileId>> = HashMap::new();
        let mut scanners_by_directory: HashMap<String, Vec<FileId>> = HashMap::new();
        let mut checkers: HashSet<FileId> = HashSet::new();
        #[allow(clippy::disallowed_methods)]
        for node in graph.nodes() {
            let python = node
                .annotations
                .get(&PYTHON_DIRECTORY_DEPENDENCIES)
                .unwrap_or_default();
            let read_inputs = node
                .annotations
                .get(&READ_INPUT_DIRECTORY_DEPENDENCIES)
                .unwrap_or_default();
            let checker_directories = node
                .annotations
                .get(&READ_INPUT_CHECKER_DIRECTORIES)
                .unwrap_or_default();
            let runs_checker = node
                .annotations
                .get_strs(&TEST_RUNTIME_KINDS)
                .is_some_and(|kinds| kinds.contains(&TYPE_CHECKER));
            if runs_checker {
                checkers.insert(node.file_id);
            }
            let rust = node
                .annotations
                .get(&RUST_DIRECTORY_DEPENDENCIES)
                .unwrap_or_default();
            for directory in python.into_iter().chain(read_inputs).chain(rust) {
                scanners_by_directory
                    .entry(directory.clone())
                    .or_default()
                    .push(node.file_id);
                readers_by_directory
                    .entry(directory)
                    .or_default()
                    .push(node.file_id);
            }
            for directory in checker_directories {
                readers_by_directory
                    .entry(directory)
                    .or_default()
                    .push(node.file_id);
            }
        }
        Self {
            readers_by_directory,
            scanners_by_directory,
            checkers,
        }
    }

    /// Returns true when a file reads a directory above `path`.
    pub fn covers(&self, path: &str) -> bool {
        self.readers_of(path).next().is_some()
    }

    /// Returns true when `file` starts a type checker.
    pub fn is_checker(&self, file: FileId) -> bool {
        self.checkers.contains(&file)
    }

    /// Returns true when a file that is no type checker run reads a directory above `path`.
    /// A path that no file has and that no revision has gives an error only when this is false.
    pub fn covers_outside_checkers(&self, path: &str) -> bool {
        directories_above(path).any(|directory| self.scanners_by_directory.contains_key(directory))
    }

    /// Adds each file that reads a directory above an affected file or above one of `paths_without_node`,
    /// and the files that reach such a reader, to `affected`. It repeats until no reader is new.
    /// The files that reach a reader are the ones that `task` selects.
    pub fn add_readers(
        &self,
        affected: &mut AffectedSet,
        graph: &ImportGraph,
        paths_without_node: &[String],
        task: SelectionTask,
    ) {
        if self.readers_by_directory.is_empty() {
            return;
        }
        let affected_paths: Vec<String> = affected
            .all_files()
            .iter()
            .filter_map(|file| graph.node(*file))
            .map(|node| node.path.as_str().to_string())
            .collect();
        let mut pending: Vec<String> = paths_without_node
            .iter()
            .cloned()
            .chain(affected_paths)
            .collect();
        loop {
            let readers: Vec<FileId> = pending
                .iter()
                .flat_map(|path| self.readers_of(path))
                .filter(|reader| !affected.is_affected(*reader))
                .collect::<HashSet<FileId>>()
                .into_iter()
                .collect();
            if readers.is_empty() {
                return;
            }
            let reached: Vec<FileId> = AffectedSet::compute(&readers, graph, task)
                .all_files()
                .iter()
                .copied()
                .filter(|file| !affected.is_affected(*file))
                .collect();
            pending = reached
                .iter()
                .filter_map(|file| graph.node(*file))
                .map(|node| node.path.as_str().to_string())
                .collect();
            affected.union_extend(reached);
        }
    }

    /// Adds the readers of the directories above each of `changed` to `affected`, like [`Self::add_readers`].
    /// A path of `changed` that the interner does not know is a path without a node, for example an added or deleted file.
    /// The paths are relative to the repository root.
    pub fn add_readers_of_changed(
        &self,
        affected: &mut AffectedSet,
        graph: &ImportGraph,
        interner: &Interner,
        changed: &[String],
        task: SelectionTask,
    ) {
        let paths_without_node: Vec<String> = changed
            .iter()
            .filter(|path| interner.lookup(path.as_str()).is_none() && self.covers(path))
            .cloned()
            .collect();
        self.add_readers(affected, graph, &paths_without_node, task);
    }

    fn readers_of<'d>(&'d self, path: &'d str) -> impl Iterator<Item = FileId> + 'd {
        directories_above(path)
            .filter_map(|directory| self.readers_by_directory.get(directory))
            .flatten()
            .copied()
    }
}

fn directories_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |current| {
        (!current.is_empty()).then(|| current.rsplit_once('/').map_or("", |(parent, _)| parent))
    })
    .skip(1)
}
