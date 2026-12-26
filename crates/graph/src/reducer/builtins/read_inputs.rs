//! `ReadInputsReducer` adds edges from a test or a source module to the files that it reads.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::Vfs;
use soll_core::{Diagnostic, ErrorCode, FileId, LineColumn};
use soll_facts::custom::read_inputs::{
    IMAGE_SNAPSHOT, IMAGE_SNAPSHOT_ANY_NAME, MODULE_ANCHORED_LITERALS, MODULE_UNANCHORED_LITERALS,
    PLAYWRIGHT_IMPORT, SCREENSHOT_MATCHER, SNAPSHOT_CONFIG, SNAPSHOT_MATCHER, TEST_INPUT_LITERALS,
    TEST_PATH_ARGUMENT_LITERALS, TEST_RUNTIME_KINDS, TEST_SCANS_PACKAGE, TYPE_CHECKER,
    TYPE_CHECKER_BUILD_PREFIX, TYPE_CHECKER_CWD_PREFIX, TYPE_CHECKER_OPEN,
    TYPE_CHECKER_PROJECT_PREFIX, TYPE_CHECKER_SPREAD, UNNAMED_SNAPSHOT,
};

use soll_resolver::compiled_output::{is_compiled_script, CompiledOutputMap};

use crate::reducer::builtins::build_output::BuildOutputSources;
use crate::reducer::builtins::compiled_output::output_map;
use crate::reducer::builtins::directory_limit::DIRECTORY_EDGE_LIMIT;
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// The sorted directories that a test or a module reads as a whole.
/// A directory with more files than [`DIRECTORY_EDGE_LIMIT`] gets this annotation instead of one edge for each file.
/// A directory with at least one file and at most [`DIRECTORY_EDGE_LIMIT`] files gets this annotation and one edge for each file,
/// so that the reader of a deleted file below the directory is found.
pub const READ_INPUT_DIRECTORY_DEPENDENCIES: AnnotationKey<Vec<String>> = AnnotationKey::new(
    "read_inputs.directory_dependencies",
    TypeTag::ReadInputDirectoryDependencies,
);

/// The sorted directories that a test reads only because it starts a type checker.
/// The directories have the same limit and the same edges as [`READ_INPUT_DIRECTORY_DEPENDENCIES`].
pub const READ_INPUT_CHECKER_DIRECTORIES: AnnotationKey<Vec<String>> = AnnotationKey::new(
    "read_inputs.checker_directories",
    TypeTag::ReadInputDirectoryDependencies,
);

/// Adds a [`EdgeKind::Resolved`] edge from a test to each file that a path
/// literal of the test names, and to each file under a directory that a path
/// literal names.
///
/// A literal resolves against the directory of the test, the package root of
/// the test, the repository root and the workspace package names. A literal
/// without a `/` resolves to an exact file only, never to a directory. A test that
/// scans or reads a path that is not a literal depends on each file of its
/// package, or on each file of its own directory tree when the package root is
/// the repository root. A literal that names the package root itself gives no
/// edge, unless it is the path argument of an fs or bundler call.
///
/// A source module that reads data files next to its own code gets the same
/// edges from [`MODULE_ANCHORED_LITERALS`] and [`MODULE_UNANCHORED_LITERALS`].
/// Both resolve against the directory of the module. A literal of the second
/// key also resolves against the package root of the module, with its leading
/// `../` segments removed. A literal that names a directory that holds the
/// module gives no edge. A literal without a `/` resolves to an exact file only.
///
/// A directory with more than [`DIRECTORY_EDGE_LIMIT`] files gives no edge. The
/// reader gets the directory in [`READ_INPUT_DIRECTORY_DEPENDENCIES`] instead.
/// A directory with at most [`DIRECTORY_EDGE_LIMIT`] files gives one edge for each file
/// and the same annotation.
///
/// The reducer removes the literal annotations from each node after it reads
/// them, so the graph cache and the output of `soll affected` never carry
/// them. The fact blobs keep them for each build that runs the reducers.
#[derive(Debug, Default)]
pub struct ReadInputsReducer;

impl ReadInputsReducer {
    /// Creates a new `ReadInputsReducer`.
    pub fn new() -> Self {
        Self
    }
}

#[derive(Default)]
struct Targets {
    files: Vec<FileId>,
    directories: Vec<String>,
    checker_directories: Vec<String>,
    checker_inputs: Vec<FileId>,
}

impl Targets {
    fn clear(&mut self) {
        self.files.clear();
        self.directories.clear();
        self.checker_directories.clear();
        self.checker_inputs.clear();
    }
}

struct Reads {
    reader: FileId,
    edges: Vec<FileEdge>,
    directories: Vec<String>,
    checker_directories: Vec<String>,
    checker_inputs: Vec<FileId>,
}

struct TestInputs<'a> {
    test: FileId,
    path: &'a str,
    literals: Vec<&'a str>,
    path_arguments: Vec<&'a str>,
    scans_package: bool,
    kinds: Vec<&'a str>,
}

impl TestInputs<'_> {
    fn has_kind(&self, kind: &str) -> bool {
        self.kinds.contains(&kind)
    }

    fn checker_working_folders(&self) -> impl Iterator<Item = &str> {
        self.kinds
            .iter()
            .filter_map(|kind| kind.strip_prefix(TYPE_CHECKER_CWD_PREFIX))
    }

    fn checker_builds(&self) -> impl Iterator<Item = &str> {
        self.kinds
            .iter()
            .filter_map(|kind| kind.strip_prefix(TYPE_CHECKER_BUILD_PREFIX))
    }

    fn checker_projects(&self) -> impl Iterator<Item = &str> {
        self.kinds
            .iter()
            .filter_map(|kind| kind.strip_prefix(TYPE_CHECKER_PROJECT_PREFIX))
    }
}

struct ModuleInputs<'a> {
    module: FileId,
    path: &'a str,
    anchored: Vec<&'a str>,
    unanchored: Vec<&'a str>,
}

fn without_leading_parents(literal: &str) -> &str {
    let mut rest = literal;
    while let Some((head, tail)) = rest.split_once('/') {
        if !matches!(head, ".." | "." | "") {
            break;
        }
        rest = tail;
    }
    if matches!(rest, ".." | ".") {
        ""
    } else {
        rest
    }
}

fn normalize_into(buffer: &mut String, base: &str, literal: &str) -> bool {
    buffer.clear();
    for part in base.split('/').filter(|part| !part.is_empty()) {
        push_segment(buffer, part);
    }
    for part in literal.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if buffer.is_empty() {
                    return false;
                }
                let keep = buffer.rfind('/').unwrap_or(0);
                buffer.truncate(keep);
            }
            part => push_segment(buffer, part),
        }
    }
    true
}

fn push_segment(buffer: &mut String, part: &str) {
    if !buffer.is_empty() {
        buffer.push('/');
    }
    buffer.push_str(part);
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn contains(directory: &str, path: &str) -> bool {
    directory.is_empty()
        || path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/'))
}

struct PathIndex<'a> {
    exact: FxHashMap<&'a str, FileId>,
    sorted: OnceLock<Vec<(&'a str, FileId)>>,
    directories: FxHashSet<&'a str>,
    segments: FxHashSet<&'a str>,
    longest: usize,
}

impl<'a> PathIndex<'a> {
    fn new(paths: impl Iterator<Item = (&'a str, FileId)>) -> Self {
        let entries: Vec<(&str, FileId)> = paths.collect();
        let (exact, (directories, segments, longest)) = rayon::join(
            || entries.iter().copied().collect::<FxHashMap<&str, FileId>>(),
            || names_of(&entries),
        );
        Self {
            exact,
            sorted: OnceLock::new(),
            directories,
            segments,
            longest,
        }
    }

    fn sorted(&self) -> &[(&'a str, FileId)] {
        self.sorted.get_or_init(|| {
            let mut sorted: Vec<(&str, FileId)> =
                self.exact.iter().map(|(path, id)| (*path, *id)).collect();
            sorted.sort_unstable_by_key(|(path, _)| *path);
            sorted
        })
    }

    fn may_name(&self, literal: &str) -> bool {
        match literal
            .rsplit('/')
            .find(|segment| !segment.is_empty() && *segment != ".")
        {
            Some("..") | None => true,
            Some(segment) => self.segments.contains(segment),
        }
    }

    fn files_under(&self, directory: &str) -> &[(&'a str, FileId)] {
        let sorted = self.sorted();
        if directory.is_empty() {
            return sorted;
        }
        if !self.directories.contains(directory) {
            return &[];
        }
        let prefix = format!("{directory}/");
        let start = sorted.partition_point(|(path, _)| *path < prefix.as_str());
        let length = sorted[start..]
            .iter()
            .take_while(|(path, _)| path.starts_with(&prefix))
            .count();
        &sorted[start..start + length]
    }

    fn under(&self, directory: &str, targets: &mut Targets) {
        let files = self.files_under(directory);
        if !files.is_empty() {
            targets.directories.push(directory.to_string());
        }
        if files.len() <= DIRECTORY_EDGE_LIMIT {
            targets.files.extend(files.iter().map(|(_, id)| *id));
        }
    }

    fn module_targets(
        &self,
        candidate: &str,
        module: &str,
        exact_only: bool,
        targets: &mut Targets,
    ) {
        if candidate.is_empty() || candidate.len() > self.longest {
            return;
        }
        if let Some(id) = self.exact.get(candidate) {
            targets.files.push(*id);
            return;
        }
        if exact_only || contains(candidate, module) {
            return;
        }
        self.under(candidate, targets);
    }

    fn targets(
        &self,
        candidate: &str,
        package: &str,
        exact_only: bool,
        path_argument: bool,
        targets: &mut Targets,
    ) {
        if candidate.is_empty() || candidate.len() > self.longest {
            return;
        }
        if let Some(id) = self.exact.get(candidate) {
            targets.files.push(*id);
            return;
        }
        if exact_only {
            return;
        }
        if contains(candidate, package) && !(path_argument && candidate == package) {
            return;
        }
        self.under(candidate, targets);
    }
}

type PathNames<'a> = (FxHashSet<&'a str>, FxHashSet<&'a str>, usize);

fn names_of<'a>(entries: &[(&'a str, FileId)]) -> PathNames<'a> {
    let mut directories = FxHashSet::default();
    let mut segments = FxHashSet::default();
    let mut longest = 0;
    for &(path, _) in entries {
        longest = longest.max(path.len());
        let Some((mut directory, name)) = path.rsplit_once('/') else {
            segments.insert(path);
            continue;
        };
        segments.insert(name);
        while directories.insert(directory) {
            match directory.rsplit_once('/') {
                Some((ancestor, segment)) => {
                    segments.insert(segment);
                    directory = ancestor;
                }
                None => {
                    segments.insert(directory);
                    break;
                }
            }
        }
    }
    (directories, segments, longest)
}

struct PackageNames<'a> {
    by_name: FxHashMap<&'a str, Vec<(usize, &'a str)>>,
    longest_name: usize,
}

impl<'a> PackageNames<'a> {
    fn new(packages: &'a [(String, String)]) -> Self {
        let mut by_name: FxHashMap<&str, Vec<(usize, &str)>> = FxHashMap::default();
        for (index, (name, path)) in packages.iter().enumerate() {
            by_name
                .entry(name.as_str())
                .or_default()
                .push((index, path.as_str()));
        }
        let longest_name = by_name.keys().map(|name| name.len()).max().unwrap_or(0);
        Self {
            by_name,
            longest_name,
        }
    }

    fn matches<'l>(&self, literal: &'l str) -> Vec<(usize, &'a str, &'l str)> {
        let mut matches = Vec::new();
        if self.by_name.is_empty() {
            return matches;
        }
        for (position, byte) in literal.bytes().enumerate().take(self.longest_name + 1) {
            if byte != b'/' {
                continue;
            }
            if let Some(entries) = self.by_name.get(&literal[..position]) {
                matches.extend(
                    entries
                        .iter()
                        .map(|(index, path)| (*index, *path, &literal[position + 1..])),
                );
            }
        }
        matches.sort_by_key(|(index, _, _)| *index);
        matches
    }
}

#[derive(Default)]
struct SnapshotConfig {
    directory: String,
    templates: Vec<String>,
    snapshot_directories: Vec<String>,
    test_directories: Vec<String>,
    dynamic: bool,
}

impl SnapshotConfig {
    fn parse(directory: &str, entries: &[&str]) -> Self {
        let mut config = Self {
            directory: directory.to_string(),
            ..Self::default()
        };
        for entry in entries {
            match entry.split_once('=') {
                Some(("template", value)) => config.templates.push(value.to_string()),
                Some(("snapshot_dir", value)) => {
                    config.snapshot_directories.push(value.to_string())
                }
                Some(("test_dir", value)) => config.test_directories.push(value.to_string()),
                Some(_) => {}
                None => config.dynamic = true,
            }
        }
        config
    }
}

struct SnapshotFolders {
    folders: Vec<(String, bool)>,
    dynamic: bool,
    in_test_folder: bool,
}

struct Resolver<'a> {
    snapshot_configs: Vec<SnapshotConfig>,
    index: PathIndex<'a>,
    packages: PackageNames<'a>,
    compiled: CompiledOutputMap,
    root: &'a std::path::Path,
    vfs: &'a dyn Vfs,
}

#[derive(Default)]
struct Scratch {
    buffer: String,
    raw: Targets,
    seen: FxHashSet<FileId>,
    unique: Vec<FileId>,
}

impl Scratch {
    fn finish(&mut self, reader: FileId) {
        self.seen.clear();
        self.unique.clear();
        for target in &self.raw.files {
            if *target != reader && self.seen.insert(*target) {
                self.unique.push(*target);
            }
        }
        self.raw.directories.sort_unstable();
        self.raw.directories.dedup();
        self.raw.checker_directories.sort_unstable();
        self.raw.checker_directories.dedup();
    }

    fn reads(&self, reader: FileId) -> Reads {
        Reads {
            reader,
            edges: resolved_edges(reader, &self.unique),
            directories: self.raw.directories.clone(),
            checker_directories: self.raw.checker_directories.clone(),
            checker_inputs: self.raw.checker_inputs.clone(),
        }
    }
}

const SCREENSHOT_EXTENSIONS: [&str; 3] = [".png", ".jpeg", ".jpg"];

fn screenshot_directories(test: &str) -> [String; 2] {
    let (directory, name) = test.rsplit_once('/').unwrap_or(("", test));
    let below = |path: String| {
        if directory.is_empty() {
            path
        } else {
            format!("{directory}/{path}")
        }
    };
    [
        below(format!("{name}-snapshots")),
        below(format!("__screenshots__/{name}")),
    ]
}

fn without_screenshot_extension(name: &str) -> Option<&str> {
    SCREENSHOT_EXTENSIONS
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
}

fn names_screenshot(literal: &str, relative: &str) -> bool {
    let Some(screenshot) = without_screenshot_extension(relative) else {
        return false;
    };
    let stem = without_screenshot_extension(literal).unwrap_or(literal);
    !stem.is_empty()
        && (screenshot == stem
            || screenshot
                .strip_prefix(stem)
                .is_some_and(|rest| rest.starts_with('-')))
}

const IMAGE_SNAPSHOT_DIRECTORY: &str = "__image_snapshots__";
const IMAGE_SNAPSHOT_SUFFIX: &str = "-snap.png";

fn squashed(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

const MAX_CONFIG_DEPTH: usize = 10;

const CONFIG_DIR: &str = "${configDir}";

fn join_config(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_string()
    } else {
        format!("{directory}/{name}")
    }
}

fn config_root(
    buffer: &mut String,
    directory: &str,
    entry: &str,
    is_include: bool,
) -> Option<String> {
    let mut literal: Vec<&str> = Vec::new();
    for part in entry.split('/') {
        if is_include && part.contains(['*', '?', '{', '[']) {
            break;
        }
        literal.push(part);
    }
    normalize_into(buffer, directory, &literal.join("/")).then(|| buffer.clone())
}

const CHECKER_EXTENSIONS: [&str; 10] = [
    ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json", ".vue",
];

fn is_checker_input(path: &str) -> bool {
    CHECKER_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
}

fn type_only_targets(graph: &ImportGraph, reader: FileId, inputs: &[FileId]) -> Vec<FileId> {
    let mut visited: FxHashSet<FileId> = inputs.iter().copied().collect();
    let mut stack: Vec<FileId> = inputs.to_vec();
    let mut targets: FxHashSet<FileId> = FxHashSet::default();
    while let Some(file) = stack.pop() {
        for edge in graph.imports(file) {
            if edge.is_type_only && edge.to != reader {
                targets.insert(edge.to);
            }
            if visited.insert(edge.to) {
                stack.push(edge.to);
            }
        }
    }
    let mut targets: Vec<FileId> = targets.into_iter().collect();
    targets.sort_unstable_by_key(|id| id.0 .0);
    targets
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

impl Resolver<'_> {
    fn screenshots(&self, test: &TestInputs<'_>, raw: &mut Targets) {
        let unnamed = test.has_kind(UNNAMED_SNAPSHOT);
        for directory in screenshot_directories(test.path) {
            for (path, id) in self.index.files_under(&directory) {
                let relative = &path[directory.len() + 1..];
                if unnamed
                    || test
                        .literals
                        .iter()
                        .any(|literal| names_screenshot(literal, relative))
                {
                    raw.files.push(*id);
                }
            }
        }
    }

    fn snapshot_folders(
        &self,
        config: &SnapshotConfig,
        test: &str,
        buffer: &mut String,
    ) -> SnapshotFolders {
        let mut folders = SnapshotFolders {
            folders: Vec::new(),
            dynamic: config.dynamic,
            in_test_folder: false,
        };
        let join = |buffer: &mut String, base: &str, path: &str| -> Option<String> {
            normalize_into(buffer, base, path).then(|| buffer.clone())
        };
        let mut test_directory = config.directory.clone();
        for candidate in &config.test_directories {
            if let Some(directory) = join(buffer, &config.directory, candidate) {
                if contains(&directory, test) {
                    folders.in_test_folder |= directory != config.directory;
                    test_directory = directory;
                }
            }
        }
        let relative = test
            .strip_prefix(test_directory.as_str())
            .map_or(test, |rest| rest.trim_start_matches('/'));
        let test_file_dir = parent(relative);
        let test_file_name = file_name(test);
        let mut snapshot_directories: Vec<String> = config
            .snapshot_directories
            .iter()
            .filter_map(|directory| join(buffer, &config.directory, directory))
            .collect();
        if snapshot_directories.is_empty() {
            snapshot_directories.push(test_directory.clone());
        }
        if config.templates.is_empty() {
            for snapshot in &snapshot_directories {
                let nested = if test_file_dir.is_empty() {
                    format!("{snapshot}/{test_file_name}-snapshots")
                } else {
                    format!("{snapshot}/{test_file_dir}/{test_file_name}-snapshots")
                };
                folders.folders.push((nested, true));
            }
        }
        for template in &config.templates {
            let (directory_part, file_part) = template.rsplit_once('/').unwrap_or(("", template));
            let names_argument = file_part.contains("{arg}");
            for snapshot in &snapshot_directories {
                let substituted = directory_part
                    .replace("{testDir}", &test_directory)
                    .replace("{snapshotDir}", snapshot)
                    .replace("{testFilePath}", relative)
                    .replace("{testFileDir}", test_file_dir)
                    .replace("{testFileName}", test_file_name);
                if substituted.contains('{') {
                    folders.dynamic = true;
                    continue;
                }
                let from_token = directory_part.starts_with("{testDir}")
                    || directory_part.starts_with("{snapshotDir}");
                let base = if from_token { "" } else { &config.directory };
                if let Some(folder) = join(buffer, base, &substituted) {
                    folders.folders.push((folder, names_argument));
                }
            }
        }
        folders
    }

    fn configured_screenshots(
        &self,
        test: &TestInputs<'_>,
        buffer: &mut String,
        raw: &mut Targets,
    ) {
        if !test.has_kind(SNAPSHOT_MATCHER) {
            return;
        }
        let unnamed = test.has_kind(UNNAMED_SNAPSHOT);
        for config in &self.snapshot_configs {
            if !contains(&config.directory, test.path) {
                continue;
            }
            let folders = self.snapshot_folders(config, test.path, buffer);
            for (folder, by_name) in &folders.folders {
                for (path, id) in self.index.files_under(folder) {
                    let relative = &path[folder.len() + 1..];
                    if !by_name
                        || unnamed
                        || test
                            .literals
                            .iter()
                            .any(|literal| names_screenshot(literal, relative))
                    {
                        raw.files.push(*id);
                    }
                }
            }
            if folders.dynamic
                && (test.has_kind(SCREENSHOT_MATCHER)
                    || test.has_kind(PLAYWRIGHT_IMPORT)
                    || folders.in_test_folder)
            {
                for (path, id) in self.index.files_under(&config.directory) {
                    if without_screenshot_extension(path).is_some() {
                        raw.files.push(*id);
                    }
                }
            }
        }
    }

    fn image_snapshots(
        &self,
        test: &TestInputs<'_>,
        package: &str,
        buffer: &mut String,
        raw: &mut Targets,
    ) {
        if !test.has_kind(IMAGE_SNAPSHOT) {
            return;
        }
        let directory = parent(test.path);
        let mut folders = vec![(
            if directory.is_empty() {
                IMAGE_SNAPSHOT_DIRECTORY.to_string()
            } else {
                format!("{directory}/{IMAGE_SNAPSHOT_DIRECTORY}")
            },
            false,
        )];
        for literal in &test.literals {
            if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
                continue;
            }
            for base in [directory, package, ""] {
                if normalize_into(buffer, base, literal)
                    && self.index.directories.contains(buffer.as_str())
                {
                    folders.push((buffer.clone(), true));
                }
            }
        }
        let prefix = squashed(file_name(test.path));
        let any_name = test.has_kind(IMAGE_SNAPSHOT_ANY_NAME);
        for (folder, named_by_literal) in folders {
            for (path, id) in self.index.files_under(&folder) {
                let relative = &path[folder.len() + 1..];
                if any_name
                    || (named_by_literal && relative.ends_with(IMAGE_SNAPSHOT_SUFFIX))
                    || squashed(relative).starts_with(&prefix)
                    || test
                        .literals
                        .iter()
                        .any(|literal| names_screenshot(literal, relative))
                {
                    raw.files.push(*id);
                }
            }
        }
    }

    fn type_checker(&self, test: &TestInputs<'_>, package: &str, raw: &mut Targets) {
        if !test.has_kind(TYPE_CHECKER) {
            return;
        }
        let mut folders: Vec<String> = Vec::new();
        let mut files: Vec<String> = Vec::new();
        let projects: Vec<&str> = test.checker_projects().collect();
        let complete = !test.has_kind(TYPE_CHECKER_OPEN)
            && self.project_inputs(test, &projects, false, package, &mut folders, &mut files);
        if !complete {
            folders = vec![package.to_string()];
            files.clear();
        } else if test.has_kind(TYPE_CHECKER_SPREAD) {
            folders.push(package.to_string());
        }
        let builds: Vec<&str> = test.checker_builds().collect();
        self.project_inputs(test, &builds, true, package, &mut folders, &mut files);
        let mut readable: Vec<FileId> = Vec::new();
        for file in &files {
            if let Some(id) = self.index.exact.get(file.as_str()) {
                readable.push(*id);
            }
        }
        raw.files.extend(readable.iter().copied());
        raw.checker_inputs.extend(readable);
        for folder in folders {
            let readable: Vec<FileId> = self
                .index
                .files_under(&folder)
                .iter()
                .filter(|(path, _)| is_checker_input(path))
                .map(|(_, id)| *id)
                .collect();
            if readable.is_empty() {
                continue;
            }
            if readable.len() <= DIRECTORY_EDGE_LIMIT {
                raw.files.extend(readable.iter().copied());
            } else {
                raw.checker_directories.push(folder);
            }
            raw.checker_inputs.extend(readable);
        }
    }

    fn project_inputs(
        &self,
        test: &TestInputs<'_>,
        projects: &[&str],
        lenient: bool,
        package: &str,
        folders: &mut Vec<String>,
        files: &mut Vec<String>,
    ) -> bool {
        let buffer = &mut String::new();
        let directory = parent(test.path);
        let mut working: Vec<String> = Vec::new();
        for cwd in test.checker_working_folders() {
            if cwd.is_empty() || cwd.starts_with('/') || cwd.contains("://") {
                continue;
            }
            for base in [directory, package] {
                if normalize_into(buffer, base, cwd)
                    && (buffer.is_empty() || self.index.directories.contains(buffer.as_str()))
                {
                    working.push(buffer.clone());
                }
            }
        }
        let bases: Vec<&str> = if working.is_empty() {
            vec![directory, package]
        } else {
            working.iter().map(String::as_str).collect()
        };
        let mut seen = 0;
        let mut complete = true;
        for project in projects.iter().copied() {
            seen += 1;
            if project.is_empty() || project.starts_with('/') || project.contains("://") {
                complete = false;
                continue;
            }
            let mut found = false;
            for base in &bases {
                if !normalize_into(buffer, base, project) {
                    continue;
                }
                let candidate =
                    if buffer.is_empty() || self.index.directories.contains(buffer.as_str()) {
                        join_config(buffer, "tsconfig.json")
                    } else {
                        buffer.clone()
                    };
                if self.index.exact.contains_key(candidate.as_str()) {
                    found = true;
                    let mut visited: FxHashSet<String> = FxHashSet::default();
                    complete &=
                        self.config_inputs(&candidate, 0, &mut visited, lenient, folders, files);
                }
            }
            complete &= found;
        }
        seen > 0 && complete
    }

    fn config_inputs(
        &self,
        config: &str,
        depth: usize,
        visited: &mut FxHashSet<String>,
        lenient: bool,
        folders: &mut Vec<String>,
        files: &mut Vec<String>,
    ) -> bool {
        if depth > MAX_CONFIG_DEPTH {
            return false;
        }
        if !visited.insert(config.to_string()) {
            return true;
        }
        files.push(config.to_string());
        let Some(settings) = self.read_config(config) else {
            return false;
        };
        let mut chain = vec![(config.to_string(), settings.clone())];
        let mut complete = self.base_configs(config, &settings, 0, lenient, &mut chain, files);
        let mut buffer = String::new();
        let mut has_roots = false;
        for (key, is_include) in [("include", true), ("files", false)] {
            let Some((path, value)) = chain
                .iter()
                .find_map(|(path, value)| value.get(key).map(|value| (path, value)))
            else {
                continue;
            };
            let Some(entries) = value.as_array() else {
                complete = false;
                continue;
            };
            has_roots = true;
            for entry in entries {
                let Some(entry) = entry.as_str() else {
                    complete = false;
                    continue;
                };
                let configured = entry.strip_prefix(CONFIG_DIR);
                if configured.is_none() && entry.contains("${") {
                    folders.push(parent(config).to_string());
                }
                let (base, relative) = match configured {
                    Some(rest) => (parent(config), rest),
                    None => (parent(path), entry),
                };
                if configured.is_some() {
                    if normalize_into(&mut buffer, parent(path), entry) {
                        if self.index.directories.contains(buffer.as_str()) {
                            folders.push(buffer.clone());
                        } else if self.index.exact.contains_key(buffer.as_str()) {
                            files.push(buffer.clone());
                        }
                    }
                    match config_root(&mut buffer, parent(path), entry, is_include) {
                        Some(root) => self.push_root(root, folders, files),
                        None => complete = false,
                    }
                }
                let Some(root) = config_root(&mut buffer, base, relative, is_include) else {
                    complete = false;
                    continue;
                };
                self.push_root(root, folders, files);
            }
        }
        if !has_roots {
            folders.push(parent(config).to_string());
        }
        let Some(references) = settings.get("references") else {
            return complete;
        };
        let Some(references) = references.as_array() else {
            return false;
        };
        for reference in references {
            let Some(path) = reference.get("path").and_then(serde_json::Value::as_str) else {
                complete = false;
                continue;
            };
            if !normalize_into(&mut buffer, parent(config), path) {
                complete = false;
                continue;
            }
            let target = if buffer.is_empty() || self.index.directories.contains(buffer.as_str()) {
                join_config(&buffer, "tsconfig.json")
            } else {
                buffer.clone()
            };
            if !self.index.exact.contains_key(target.as_str()) {
                complete = false;
                continue;
            }
            complete &= self.config_inputs(&target, depth + 1, visited, lenient, folders, files);
        }
        complete
    }

    fn push_root(&self, root: String, folders: &mut Vec<String>, files: &mut Vec<String>) {
        if root.is_empty() || self.index.directories.contains(root.as_str()) {
            folders.push(root);
        } else {
            files.push(root);
        }
    }

    fn base_configs(
        &self,
        config: &str,
        settings: &serde_json::Value,
        depth: usize,
        lenient: bool,
        chain: &mut Vec<(String, serde_json::Value)>,
        files: &mut Vec<String>,
    ) -> bool {
        let Some(extends) = settings.get("extends") else {
            return true;
        };
        if depth > MAX_CONFIG_DEPTH {
            return false;
        }
        let entries: Vec<&serde_json::Value> = match extends.as_array() {
            Some(entries) if lenient => entries.iter().rev().collect(),
            Some(_) => return false,
            None => vec![extends],
        };
        let mut complete = true;
        for entry in entries {
            let Some(next) = self.extended_config(parent(config), entry, lenient) else {
                complete = false;
                continue;
            };
            if chain.iter().any(|(path, _)| *path == next) {
                complete &= lenient;
                continue;
            }
            files.push(next.clone());
            let Some(value) = self.read_config(&next) else {
                complete = false;
                continue;
            };
            chain.push((next.clone(), value.clone()));
            complete &= self.base_configs(&next, &value, depth + 1, lenient, chain, files);
        }
        complete
    }

    fn extended_config(
        &self,
        directory: &str,
        extends: &serde_json::Value,
        lenient: bool,
    ) -> Option<String> {
        let path = extends.as_str()?;
        let mut buffer = String::new();
        let mut targets: Vec<String> = Vec::new();
        if path.starts_with('.') {
            if normalize_into(&mut buffer, directory, path) {
                targets.push(buffer.clone());
            }
        } else if lenient {
            for (_, package, rest) in self.packages.matches(path) {
                if normalize_into(&mut buffer, package, rest) {
                    targets.push(buffer.clone());
                }
            }
        }
        targets.into_iter().find_map(|target| {
            let with_extension = format!("{target}.json");
            [target, with_extension]
                .into_iter()
                .find(|candidate| self.index.exact.contains_key(candidate.as_str()))
        })
    }

    fn read_config(&self, path: &str) -> Option<serde_json::Value> {
        let text = self.vfs.read_to_string(&self.root.join(path)).ok()?;
        serde_json::from_str(&soll_core::jsonc::strip_jsonc(&text)).ok()
    }

    fn compiled_sources(&self, candidate: &str, raw: &mut Targets) {
        if !is_compiled_script(candidate) || self.index.exact.contains_key(candidate) {
            return;
        }
        for source in self.compiled.sources_of(candidate) {
            if let Some(id) = self.index.exact.get(source.as_str()) {
                raw.files.push(*id);
            }
        }
    }

    fn resolve_literal(
        &self,
        literal: &str,
        path_argument: bool,
        directory: &str,
        package: &str,
        buffer: &mut String,
        raw: &mut Targets,
    ) {
        if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
            return;
        }
        let exact_only = !literal.contains('/');
        if is_compiled_script(literal) || self.index.may_name(literal) {
            for base in [directory, package, ""] {
                if normalize_into(buffer, base, literal) {
                    self.index
                        .targets(buffer, package, exact_only, path_argument, raw);
                    self.compiled_sources(buffer, raw);
                }
            }
        }
        if exact_only {
            return;
        }
        for (_, path, rest) in self.packages.matches(literal) {
            if normalize_into(buffer, path, rest) {
                self.index
                    .targets(buffer, package, false, path_argument, raw);
            }
        }
    }

    fn module_candidate(
        &self,
        base: &str,
        literal: &str,
        exact_only: bool,
        module: &str,
        scratch: &mut Scratch,
    ) {
        if !literal.is_empty()
            && (is_compiled_script(literal) || self.index.may_name(literal))
            && normalize_into(&mut scratch.buffer, base, literal)
        {
            self.index
                .module_targets(&scratch.buffer, module, exact_only, &mut scratch.raw);
            self.compiled_sources(&scratch.buffer, &mut scratch.raw);
        }
    }

    fn resolve_module_literal(
        &self,
        literal: &str,
        anchored: bool,
        module: &str,
        package: &str,
        scratch: &mut Scratch,
    ) {
        if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
            return;
        }
        let exact_only = !literal.contains('/');
        self.module_candidate(parent(module), literal, exact_only, module, scratch);
        if !anchored {
            let stripped = without_leading_parents(literal);
            self.module_candidate(package, stripped, exact_only, module, scratch);
        }
    }

    fn resolve_module(&self, module: &ModuleInputs<'_>, package: &str, scratch: &mut Scratch) {
        scratch.raw.clear();
        for (literals, anchored) in [(&module.anchored, true), (&module.unanchored, false)] {
            for literal in literals {
                self.resolve_module_literal(literal, anchored, module.path, package, scratch);
            }
        }
        scratch.finish(module.module);
    }

    fn resolve(&self, test: &TestInputs<'_>, package: &str, scratch: &mut Scratch) {
        let directory = parent(test.path);
        scratch.raw.clear();
        for literal in &test.literals {
            self.resolve_literal(
                literal,
                test.path_arguments.contains(literal),
                directory,
                package,
                &mut scratch.buffer,
                &mut scratch.raw,
            );
        }
        self.screenshots(test, &mut scratch.raw);
        self.configured_screenshots(test, &mut scratch.buffer, &mut scratch.raw);
        self.image_snapshots(test, package, &mut scratch.buffer, &mut scratch.raw);
        self.type_checker(test, package, &mut scratch.raw);
        if test.scans_package {
            let scope = if package.is_empty() {
                directory
            } else {
                package
            };
            self.index.under(scope, &mut scratch.raw);
        }
        scratch.finish(test.test);
    }
}

impl GraphReducer for ReadInputsReducer {
    fn name(&self) -> &str {
        "ReadInputs"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let reads = build_reads(ctx);
        let build_output_edges = build_output_reads(ctx);
        drop_literals(ctx);
        for edge in build_output_edges.edges {
            ctx.graph.add_edge(edge);
        }
        for diagnostic in build_output_edges.diagnostics {
            ctx.diagnostics.push(diagnostic);
        }
        let mut directories: FxHashMap<FileId, BTreeSet<String>> = FxHashMap::default();
        let mut checker_directories: FxHashMap<FileId, BTreeSet<String>> = FxHashMap::default();
        for read in reads {
            if !read.checker_inputs.is_empty() {
                let targets = type_only_targets(ctx.graph, read.reader, &read.checker_inputs);
                for edge in resolved_edges(read.reader, &targets) {
                    ctx.graph.add_edge(edge);
                }
            }
            for edge in read.edges {
                ctx.graph.add_edge(edge);
            }
            if !read.directories.is_empty() {
                directories
                    .entry(read.reader)
                    .or_default()
                    .extend(read.directories);
            }
            if !read.checker_directories.is_empty() {
                checker_directories
                    .entry(read.reader)
                    .or_default()
                    .extend(read.checker_directories);
            }
        }
        for (reader, directories) in checker_directories {
            if let Some(node) = ctx.graph.node_mut(reader) {
                let directories: Vec<String> = directories.into_iter().collect();
                node.annotations
                    .set(&READ_INPUT_CHECKER_DIRECTORIES, &directories);
            }
        }
        for (reader, directories) in directories {
            if let Some(node) = ctx.graph.node_mut(reader) {
                let directories: Vec<String> = directories.into_iter().collect();
                node.annotations
                    .set(&READ_INPUT_DIRECTORY_DEPENDENCIES, &directories);
            }
        }
    }
}

fn package_roots<'a>(
    ctx: &ReducerContext<'_>,
    paths: impl Iterator<Item = &'a str>,
) -> FxHashMap<&'a str, String> {
    let mut roots: FxHashMap<&str, String> = FxHashMap::default();
    for path in paths {
        let mut visited: Vec<&str> = Vec::new();
        let mut current = parent(path);
        let root = loop {
            if let Some(root) = roots.get(current) {
                break root.clone();
            }
            visited.push(current);
            if has_package_json(ctx, current) {
                break current.to_string();
            }
            if current.is_empty() {
                break String::new();
            }
            current = parent(current);
        };
        for directory in visited {
            roots.insert(directory, root.clone());
        }
    }
    roots
}

fn has_package_json(ctx: &ReducerContext<'_>, directory: &str) -> bool {
    ctx.vfs
        .is_file(&ctx.root.join(directory).join("package.json"))
}

const INHERITED_KINDS: [&str; 6] = [
    SNAPSHOT_MATCHER,
    SCREENSHOT_MATCHER,
    UNNAMED_SNAPSHOT,
    IMAGE_SNAPSHOT,
    IMAGE_SNAPSHOT_ANY_NAME,
    PLAYWRIGHT_IMPORT,
];

fn is_test_entry(path: &str) -> bool {
    let name = file_name(path);
    name.contains(".test.") || name.contains(".spec.")
}

fn helper_kinds(ctx: &ReducerContext<'_>) -> FxHashMap<FileId, Vec<&'static str>> {
    let mut inherited: FxHashMap<FileId, Vec<&'static str>> = FxHashMap::default();
    for helper in ctx.graph.nodes_by_path() {
        let kinds = helper
            .annotations
            .get_strs(&TEST_RUNTIME_KINDS)
            .unwrap_or_default();
        if !kinds.contains(&SNAPSHOT_MATCHER)
            && !kinds.contains(&IMAGE_SNAPSHOT)
            && !kinds.contains(&PLAYWRIGHT_IMPORT)
        {
            continue;
        }
        let mut visited: FxHashSet<FileId> = FxHashSet::default();
        visited.insert(helper.file_id);
        let mut stack = vec![helper.file_id];
        while let Some(file) = stack.pop() {
            for edge in ctx.graph.imported_by(file) {
                if edge.is_type_only || !visited.insert(edge.from) {
                    continue;
                }
                stack.push(edge.from);
                let Some(importer) = ctx.graph.node(edge.from) else {
                    continue;
                };
                if is_test_entry(importer.path.as_str()) {
                    let slot = inherited.entry(edge.from).or_default();
                    for kind in INHERITED_KINDS {
                        let wanted = match kind {
                            UNNAMED_SNAPSHOT => kinds.contains(&SNAPSHOT_MATCHER),
                            IMAGE_SNAPSHOT_ANY_NAME => kinds.contains(&IMAGE_SNAPSHOT),
                            other => kinds.contains(&other),
                        };
                        if wanted && !slot.contains(&kind) {
                            slot.push(kind);
                        }
                    }
                }
            }
        }
    }
    inherited
}

fn build_reads(ctx: &ReducerContext<'_>) -> Vec<Reads> {
    let nodes: Vec<&FileNode> = ctx.graph.nodes_by_path().collect();
    let inherited = helper_kinds(ctx);
    let tests: Vec<TestInputs<'_>> = nodes
        .par_iter()
        .filter_map(|node| {
            let literals = node
                .annotations
                .get_strs(&TEST_INPUT_LITERALS)
                .unwrap_or_default();
            let path_arguments = node
                .annotations
                .get_strs(&TEST_PATH_ARGUMENT_LITERALS)
                .unwrap_or_default();
            let scans_package = node
                .annotations
                .get(&TEST_SCANS_PACKAGE)
                .unwrap_or_default();
            let mut kinds = node
                .annotations
                .get_strs(&TEST_RUNTIME_KINDS)
                .unwrap_or_default();
            if let Some(extra) = inherited.get(&node.file_id) {
                kinds.extend(extra.iter().copied());
            }
            (!literals.is_empty() || scans_package || !kinds.is_empty()).then(|| TestInputs {
                test: node.file_id,
                path: node.path.as_str(),
                literals,
                path_arguments,
                scans_package,
                kinds,
            })
        })
        .collect();
    let modules: Vec<ModuleInputs<'_>> = nodes
        .par_iter()
        .filter_map(|node| {
            let anchored = node
                .annotations
                .get_strs(&MODULE_ANCHORED_LITERALS)
                .unwrap_or_default();
            let unanchored = node
                .annotations
                .get_strs(&MODULE_UNANCHORED_LITERALS)
                .unwrap_or_default();
            (!anchored.is_empty() || !unanchored.is_empty()).then(|| ModuleInputs {
                module: node.file_id,
                path: node.path.as_str(),
                anchored,
                unanchored,
            })
        })
        .collect();
    if tests.is_empty() && modules.is_empty() {
        return Vec::new();
    }
    let packages: Vec<(String, String)> = ctx
        .topology
        .packages()
        .iter()
        .filter_map(|package| {
            let relative = package.path.strip_prefix(ctx.root).ok()?;
            Some((
                package.name.clone(),
                relative.to_string_lossy().replace('\\', "/"),
            ))
        })
        .collect();
    let snapshot_configs: Vec<SnapshotConfig> = nodes
        .iter()
        .filter_map(|node| {
            let entries = node.annotations.get_strs(&SNAPSHOT_CONFIG)?;
            Some(SnapshotConfig::parse(parent(node.path.as_str()), &entries))
        })
        .collect();
    let resolver = Resolver {
        snapshot_configs,
        index: PathIndex::new(nodes.iter().map(|node| (node.path.as_str(), node.file_id))),
        packages: PackageNames::new(&packages),
        compiled: output_map(ctx, nodes.iter().map(|node| node.path.as_str())),
        root: ctx.root,
        vfs: ctx.vfs,
    };
    let roots = package_roots(
        ctx,
        tests
            .iter()
            .map(|test| test.path)
            .chain(modules.iter().map(|module| module.path)),
    );
    let mut reads: Vec<Reads> = tests
        .par_iter()
        .map_init(Scratch::default, |scratch, test| {
            let package = roots[parent(test.path)].as_str();
            resolver.resolve(test, package, scratch);
            scratch.reads(test.test)
        })
        .collect();
    let module_reads: Vec<Reads> = modules
        .par_iter()
        .map_init(Scratch::default, |scratch, module| {
            let package = roots[parent(module.path)].as_str();
            resolver.resolve_module(module, package, scratch);
            scratch.reads(module.module)
        })
        .collect();
    reads.extend(module_reads);
    reads
}

struct BuildOutputReads {
    edges: Vec<FileEdge>,
    diagnostics: Vec<Diagnostic>,
}

fn line_of_name(source: &str, path: &str) -> Option<u32> {
    let name = file_name(path);
    let offset = source.find(name)?;
    let line = source[..offset]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1;
    u32::try_from(line).ok()
}

pub const UNLINKED_OUTPUT_MARKER: &str = "' to the source of the build output '";

fn unresolved_output(ctx: &ReducerContext<'_>, reader: &str, path: &str) -> Diagnostic {
    let line = ctx
        .vfs
        .read_to_string(&ctx.root.join(reader))
        .ok()
        .and_then(|source| line_of_name(&source, path));
    let diagnostic = Diagnostic::new(
        ErrorCode::UnresolvedImport,
        format!(
            "cannot link '{reader}{UNLINKED_OUTPUT_MARKER}{path}': the package manifest does not declare it; declare it in main, module, browser, unpkg, jsdelivr or exports"
        ),
    )
    .with_file(reader)
    .with_help("declare the output in the package manifest: main, module, browser, unpkg, jsdelivr or exports");
    match line {
        Some(line) => diagnostic.with_location(LineColumn { line, column: 1 }),
        None => diagnostic,
    }
}

fn build_output_reads(ctx: &mut ReducerContext<'_>) -> BuildOutputReads {
    let mut reads = BuildOutputReads {
        edges: Vec::new(),
        diagnostics: Vec::new(),
    };
    let Some(files) = ctx.file_set else {
        return reads;
    };
    struct Reader {
        id: FileId,
        path: String,
        literals: Vec<String>,
        reads: Vec<String>,
    }
    let readers: Vec<Reader> = ctx
        .graph
        .nodes_by_path()
        .filter_map(|node| {
            let literals = node
                .annotations
                .get_strs(&TEST_INPUT_LITERALS)
                .unwrap_or_default();
            let reads = node
                .annotations
                .get_strs(&TEST_PATH_ARGUMENT_LITERALS)
                .unwrap_or_default();
            (!literals.is_empty()).then(|| Reader {
                id: node.file_id,
                path: node.path.to_string(),
                literals: literals.iter().map(ToString::to_string).collect(),
                reads: reads.iter().map(ToString::to_string).collect(),
            })
        })
        .collect();
    let roots = package_roots(ctx, readers.iter().map(|reader| reader.path.as_str()));
    let roots: FxHashMap<String, String> = roots
        .into_iter()
        .map(|(directory, root)| (directory.to_string(), root))
        .collect();
    let sources = BuildOutputSources::default();
    let mut buffer = String::new();
    for reader in &readers {
        let directory = parent(&reader.path);
        let package = roots.get(directory).map_or("", String::as_str);
        for literal in &reader.literals {
            if !literal.contains('/')
                || literal.starts_with('/')
                || literal.contains("://")
                || !is_compiled_script(literal)
            {
                continue;
            }
            let mut paths: Vec<String> = Vec::new();
            for base in [directory, package, ""] {
                if normalize_into(&mut buffer, base, literal) && !paths.contains(&buffer) {
                    paths.push(buffer.clone());
                }
            }
            if paths.iter().any(|path| files.contains(path.as_str())) {
                continue;
            }
            let mut linked = false;
            for path in &paths {
                let source = sources
                    .source_of_path(path, ctx)
                    .or_else(|| sources.source_of_declared_output(path, ctx));
                if let Some(source) = source {
                    linked = true;
                    if source != reader.id {
                        reads.edges.extend(resolved_edges(reader.id, &[source]));
                    }
                }
            }
            if !linked && reader.reads.contains(literal) {
                if let Some(path) = paths.first() {
                    if sources.is_ignored_output(path, ctx) {
                        reads
                            .diagnostics
                            .push(unresolved_output(ctx, &reader.path, path));
                    }
                }
            }
        }
    }
    reads
}

fn resolved_edges(from: FileId, targets: &[FileId]) -> Vec<FileEdge> {
    targets
        .iter()
        .map(|target| FileEdge {
            from,
            to: *target,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        })
        .collect()
}

fn drop_literals(ctx: &mut ReducerContext<'_>) {
    let carriers: Vec<FileId> = ctx
        .graph
        .nodes_by_path()
        .filter(|node| {
            node.annotations.has(&TEST_INPUT_LITERALS)
                || node.annotations.has(&TEST_PATH_ARGUMENT_LITERALS)
                || node.annotations.has(&MODULE_ANCHORED_LITERALS)
                || node.annotations.has(&MODULE_UNANCHORED_LITERALS)
        })
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&TEST_INPUT_LITERALS);
            node.annotations.remove(&TEST_PATH_ARGUMENT_LITERALS);
            node.annotations.remove(&MODULE_ANCHORED_LITERALS);
            node.annotations.remove(&MODULE_UNANCHORED_LITERALS);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use soll_core::InternId;

    use super::*;

    const PATHS: [&str; 15] = [
        "package.json",
        "Makefile",
        "docs/guide.md",
        "packages/ui/package.json",
        "packages/ui/src/a.ts",
        "packages/ui/src/b.ts",
        "packages/ui/test/x.test.ts",
        "packages/ui/fixtures/data.json",
        "packages/ui/fixtures/sub/deep.json",
        "packages/app/package.json",
        "packages/app/src/index.ts",
        "packages/app/test/bundle/entry.test.ts",
        "packages/app/test/bundle/styles.css",
        "e2e/specs/pages.spec.ts",
        "e2e/specs/data.json",
    ];

    const PACKAGES: [(&str, &str); 5] = [
        ("@acme/ui", "packages/ui"),
        ("@acme/app", "packages/app"),
        ("ui", "packages/ui"),
        ("@acme/ui", "packages/app"),
        ("@acme/root", ""),
    ];

    const POOL: [&str; 22] = [
        "",
        ".",
        "..",
        "docs",
        "guide.md",
        "packages",
        "ui",
        "src",
        "a.ts",
        "fixtures",
        "data.json",
        "sub",
        "deep.json",
        "@acme",
        "test",
        "bundle",
        "e2e",
        "specs",
        "nope",
        "Makefile",
        "package.json",
        "app",
    ];

    const CONTEXTS: [(&str, &str); 4] = [
        ("packages/ui/test/x.test.ts", "packages/ui"),
        ("packages/app/test/bundle/entry.test.ts", "packages/app"),
        ("e2e/specs/pages.spec.ts", ""),
        ("packages/ui/fixtures/sub/probe.test.ts", "packages/ui"),
    ];

    fn file_id(index: usize) -> FileId {
        FileId::new(InternId(index as u32 + 1))
    }

    fn reference_normalize(base: &str, literal: &str) -> Option<String> {
        let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
        for part in literal.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        Some(parts.join("/"))
    }

    fn reference_under(by_path: &BTreeMap<String, FileId>, directory: &str) -> Vec<FileId> {
        if directory.is_empty() {
            return by_path.values().copied().collect();
        }
        let prefix = format!("{directory}/");
        by_path
            .range(prefix.clone()..)
            .take_while(|(path, _)| path.starts_with(&prefix))
            .map(|(_, id)| *id)
            .collect()
    }

    fn reference_contains(directory: &str, path: &str) -> bool {
        directory.is_empty() || path == directory || path.starts_with(&format!("{directory}/"))
    }

    fn reference_targets(
        by_path: &BTreeMap<String, FileId>,
        candidate: &str,
        package: &str,
        exact_only: bool,
        path_argument: bool,
    ) -> Vec<FileId> {
        if let Some(id) = by_path.get(candidate) {
            return vec![*id];
        }
        if exact_only {
            return Vec::new();
        }
        if reference_contains(candidate, package) && !(path_argument && candidate == package) {
            return Vec::new();
        }
        reference_under(by_path, candidate)
    }

    fn reference_resolve(
        by_path: &BTreeMap<String, FileId>,
        packages: &[(String, String)],
        test: &TestInputs<'_>,
        package: &str,
    ) -> Vec<FileId> {
        let directory = parent(test.path);
        let mut targets: Vec<FileId> = Vec::new();
        for literal in &test.literals {
            if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
                continue;
            }
            let mut candidates: Vec<String> = [directory, package, ""]
                .iter()
                .filter_map(|base| reference_normalize(base, literal))
                .collect();
            for (name, path) in packages {
                if let Some(rest) = literal.strip_prefix(&format!("{name}/")) {
                    candidates.extend(reference_normalize(path, rest));
                }
            }
            let exact_only = !literal.contains('/');
            let path_argument = test.path_arguments.contains(literal);
            for candidate in candidates.iter().filter(|candidate| !candidate.is_empty()) {
                targets.extend(reference_targets(
                    by_path,
                    candidate,
                    package,
                    exact_only,
                    path_argument,
                ));
            }
        }
        if test.scans_package {
            let scope = if package.is_empty() {
                directory
            } else {
                package
            };
            targets.extend(reference_under(by_path, scope));
        }
        let mut seen = FxHashSet::default();
        targets
            .into_iter()
            .filter(|target| *target != test.test && seen.insert(*target))
            .collect()
    }

    fn literals() -> Vec<String> {
        let mut literals: Vec<String> = POOL.iter().map(|segment| segment.to_string()).collect();
        let mut previous = literals.clone();
        for depth in 2..=4 {
            let mut next = Vec::new();
            for prefix in &previous {
                for (position, segment) in POOL.iter().enumerate() {
                    if depth == 4 && position % 11 != prefix.len() % 11 {
                        continue;
                    }
                    next.push(format!("{prefix}/{segment}"));
                }
            }
            literals.extend(next.iter().cloned());
            previous = next;
        }
        literals.extend(
            [
                "/docs/guide.md",
                "https://example.invalid/docs/guide.md",
                "@acme/ui/fixtures/data.json",
                "@acme/ui/",
                "@acme/ui/./",
                "@acme/ui",
                "@acme/root/docs",
                "@acme/app/../ui/src",
                "ui/src/a.ts",
                "ui/",
                "ünï/cödé/data.json",
                "packages/ui/test/../fixtures/data.json",
                "../../docs/guide.md",
                "../../../docs/guide.md",
                "./packages/",
                "packages/ui/src/a.ts/",
            ]
            .iter()
            .map(|literal| literal.to_string()),
        );
        literals
    }

    #[test]
    fn read_inputs_resolver_equals_the_per_literal_reference_for_every_literal() {
        let by_path: BTreeMap<String, FileId> = PATHS
            .iter()
            .enumerate()
            .map(|(index, path)| (path.to_string(), file_id(index)))
            .collect();
        let packages: Vec<(String, String)> = PACKAGES
            .iter()
            .map(|(name, path)| (name.to_string(), path.to_string()))
            .collect();
        let resolver = Resolver {
            snapshot_configs: Vec::new(),
            index: PathIndex::new(
                PATHS
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&packages),
            compiled: CompiledOutputMap::default(),
            root: std::path::Path::new(""),
            vfs: &soll_core::vfs::OsFs,
        };
        let literals = literals();
        let mut scratch = Scratch::default();
        let mut resolved = 0;
        for (path, package) in CONTEXTS {
            for literal in &literals {
                for path_argument in [false, true] {
                    let test = TestInputs {
                        kinds: Vec::new(),
                        test: file_id(PATHS.len()),
                        path,
                        literals: vec![literal.as_str()],
                        path_arguments: if path_argument {
                            vec![literal.as_str()]
                        } else {
                            Vec::new()
                        },
                        scans_package: false,
                    };
                    resolver.resolve(&test, package, &mut scratch);
                    let expected = reference_resolve(&by_path, &packages, &test, package);
                    assert_eq!(
                        scratch.unique, expected,
                        "{path} {literal:?} {path_argument}"
                    );
                    resolved += usize::from(!expected.is_empty());
                }
            }
            let scan = TestInputs {
                kinds: Vec::new(),
                test: file_id(PATHS.len()),
                path,
                literals: Vec::new(),
                path_arguments: Vec::new(),
                scans_package: true,
            };
            resolver.resolve(&scan, package, &mut scratch);
            let expected = reference_resolve(&by_path, &packages, &scan, package);
            assert_eq!(scratch.unique, expected, "{path} scans the package");
            resolved += usize::from(!expected.is_empty());
        }
        assert!(resolved > 1000, "the control resolved {resolved} cases");
    }

    #[test]
    fn read_inputs_resolver_equals_the_reference_for_many_literals_of_one_test() {
        let by_path: BTreeMap<String, FileId> = PATHS
            .iter()
            .enumerate()
            .map(|(index, path)| (path.to_string(), file_id(index)))
            .collect();
        let packages: Vec<(String, String)> = PACKAGES
            .iter()
            .map(|(name, path)| (name.to_string(), path.to_string()))
            .collect();
        let resolver = Resolver {
            snapshot_configs: Vec::new(),
            index: PathIndex::new(
                PATHS
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&packages),
            compiled: CompiledOutputMap::default(),
            root: std::path::Path::new(""),
            vfs: &soll_core::vfs::OsFs,
        };
        let literals = literals();
        let mut scratch = Scratch::default();
        for (path, package) in CONTEXTS {
            for chunk in literals.chunks(37) {
                let test = TestInputs {
                    kinds: Vec::new(),
                    test: file_id(PATHS.len()),
                    path,
                    literals: chunk.iter().map(String::as_str).collect(),
                    path_arguments: chunk.iter().map(String::as_str).step_by(2).collect(),
                    scans_package: false,
                };
                resolver.resolve(&test, package, &mut scratch);
                let expected = reference_resolve(&by_path, &packages, &test, package);
                assert_eq!(scratch.unique, expected, "{path}");
            }
        }
    }

    #[test]
    fn read_inputs_names_of_equal_the_directories_and_segments_of_each_path() {
        let paths = [
            "a/b/c.ts",
            "a/b/d.ts",
            "a//e.ts",
            "/f.ts",
            "g.ts",
            "a/h/i/j.ts",
        ];
        let entries: Vec<(&str, FileId)> = paths
            .iter()
            .enumerate()
            .map(|(index, path)| (*path, file_id(index)))
            .collect();
        let (directories, segments, longest) = names_of(&entries);
        let mut expected_directories = FxHashSet::default();
        let mut expected_segments = FxHashSet::default();
        for path in paths {
            let mut start = 0;
            for segment in path.split('/') {
                let end = start + segment.len();
                expected_segments.insert(segment);
                if end < path.len() {
                    expected_directories.insert(&path[..end]);
                }
                start = end + 1;
            }
        }
        assert_eq!(directories, expected_directories);
        assert_eq!(segments, expected_segments);
        assert_eq!(longest, "a/h/i/j.ts".len());
    }

    #[test]
    fn read_inputs_normalize_resolves_parent_segments() {
        let mut buffer = String::new();
        assert!(normalize_into(
            &mut buffer,
            "packages/ui/test",
            "../MARKS.md"
        ));
        assert_eq!(buffer, "packages/ui/MARKS.md");
        assert!(!normalize_into(&mut buffer, "", "../x"));
    }

    #[test]
    fn read_inputs_targets_of_a_bare_word_are_an_exact_file_only() {
        let index =
            PathIndex::new([("docs/guide.md", file_id(0)), ("Makefile", file_id(1))].into_iter());
        let mut targets = Targets::default();
        index.targets("docs", "", true, false, &mut targets);
        assert!(targets.files.is_empty());
        index.targets("docs", "", false, false, &mut targets);
        assert_eq!(targets.files, vec![file_id(0)]);
        targets.clear();
        index.targets("Makefile", "", true, false, &mut targets);
        assert_eq!(targets.files, vec![file_id(1)]);
    }

    fn numbered_files(directory: &str, count: usize) -> PathIndex<'static> {
        let paths: &'static [String] = Box::leak(
            (0..count)
                .map(|index| format!("{directory}/f{index:02}.json"))
                .collect::<Vec<String>>()
                .into_boxed_slice(),
        );
        PathIndex::new(
            paths
                .iter()
                .enumerate()
                .map(|(index, path)| (path.as_str(), file_id(index))),
        )
    }

    #[test]
    fn read_inputs_targets_of_a_directory_at_the_limit_are_its_files_and_the_directory() {
        let index = numbered_files("data", DIRECTORY_EDGE_LIMIT);
        let mut targets = Targets::default();
        index.targets("data", "", false, false, &mut targets);
        assert_eq!(targets.files.len(), DIRECTORY_EDGE_LIMIT);
        assert_eq!(targets.directories, vec!["data".to_string()]);
    }

    #[test]
    fn read_inputs_targets_of_a_directory_without_a_file_are_empty() {
        let index = numbered_files("data", 1);
        let mut targets = Targets::default();
        index.targets("other", "", false, false, &mut targets);
        assert!(targets.files.is_empty());
        assert!(targets.directories.is_empty());
    }

    #[test]
    fn read_inputs_targets_of_a_directory_above_the_limit_are_the_directory() {
        let index = numbered_files("data", DIRECTORY_EDGE_LIMIT + 1);
        let mut targets = Targets::default();
        index.targets("data", "", false, false, &mut targets);
        assert!(targets.files.is_empty());
        assert_eq!(targets.directories, vec!["data".to_string()]);
    }

    #[test]
    fn read_inputs_targets_skip_an_ancestor_of_the_package() {
        let index = PathIndex::new([("packages/ui/a.ts", file_id(0))].into_iter());
        let mut targets = Targets::default();
        index.targets("packages", "packages/ui", false, false, &mut targets);
        assert!(targets.files.is_empty());
    }

    #[test]
    fn read_inputs_targets_skip_a_candidate_longer_than_any_path() {
        let index = PathIndex::new([("a/b.ts", file_id(0))].into_iter());
        let mut targets = Targets::default();
        index.targets("a/b.ts/c.ts", "", false, false, &mut targets);
        assert!(targets.files.is_empty());
        index.targets("a/b.ts", "", false, false, &mut targets);
        assert_eq!(targets.files, vec![file_id(0)]);
    }

    #[test]
    fn read_inputs_may_name_rejects_a_literal_whose_last_segment_is_in_no_path() {
        let index = PathIndex::new([("docs/guide.md", file_id(0))].into_iter());
        assert!(index.may_name("guide.md"));
        assert!(index.may_name("x/docs/"));
        assert!(index.may_name("../.."));
        assert!(!index.may_name("label-0123"));
        assert!(!index.may_name("docs/other.md"));
    }

    const PACKAGE_FILES: [&str; 4] = [
        "pkg/package.json",
        "pkg/src/unrelated.ts",
        "pkg/test/a.test.ts",
        "pkg/fixtures/data.json",
    ];

    fn resolved_package_files(literals: &[&str], path_arguments: &[&str]) -> Vec<&'static str> {
        let packages: Vec<(String, String)> = Vec::new();
        let resolver = Resolver {
            snapshot_configs: Vec::new(),
            index: PathIndex::new(
                PACKAGE_FILES
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&packages),
            compiled: CompiledOutputMap::default(),
            root: std::path::Path::new(""),
            vfs: &soll_core::vfs::OsFs,
        };
        let test = TestInputs {
            kinds: Vec::new(),
            test: file_id(2),
            path: PACKAGE_FILES[2],
            literals: literals.to_vec(),
            path_arguments: path_arguments.to_vec(),
            scans_package: false,
        };
        let mut scratch = Scratch::default();
        resolver.resolve(&test, "pkg", &mut scratch);
        scratch
            .unique
            .iter()
            .map(|target| {
                PACKAGE_FILES
                    .iter()
                    .enumerate()
                    .find(|(index, _)| file_id(*index) == *target)
                    .map(|(_, path)| *path)
                    .expect("a known file")
            })
            .collect()
    }

    #[test]
    fn read_inputs_targets_skip_the_package_itself_for_a_literal() {
        let index = PathIndex::new([("pkg/src/a.ts", file_id(0))].into_iter());
        let mut targets = Targets::default();
        index.targets("pkg", "pkg", false, false, &mut targets);
        assert!(targets.files.is_empty());
    }

    #[test]
    fn read_inputs_targets_name_the_package_itself_for_a_path_argument() {
        let index = PathIndex::new([("pkg/src/a.ts", file_id(0))].into_iter());
        let mut targets = Targets::default();
        index.targets("pkg", "pkg", false, true, &mut targets);
        assert_eq!(targets.files, vec![file_id(0)]);
    }

    #[test]
    fn read_inputs_targets_skip_an_ancestor_of_the_package_for_a_path_argument() {
        let index = PathIndex::new([("pkg/sub/a.ts", file_id(0))].into_iter());
        let mut targets = Targets::default();
        index.targets("pkg", "pkg/sub", false, true, &mut targets);
        assert!(targets.files.is_empty());
    }

    #[test]
    fn read_inputs_path_argument_of_the_package_root_names_each_file_of_the_package() {
        for literal in ["./", "../"] {
            let resolved = resolved_package_files(&[literal], &[literal]);
            assert!(resolved.contains(&"pkg/src/unrelated.ts"), "{resolved:?}");
            assert!(resolved.contains(&"pkg/fixtures/data.json"), "{resolved:?}");
        }
    }

    #[test]
    fn read_inputs_path_argument_does_not_name_the_package_for_another_literal() {
        let resolved = resolved_package_files(&["./"], &["../"]);
        assert!(!resolved.contains(&"pkg/src/unrelated.ts"), "{resolved:?}");
    }

    #[test]
    fn read_inputs_dot_slash_literal_does_not_name_an_unrelated_file_of_the_package() {
        let resolved = resolved_package_files(&["./"], &[]);
        assert!(!resolved.contains(&"pkg/src/unrelated.ts"), "{resolved:?}");
        assert!(
            !resolved.contains(&"pkg/fixtures/data.json"),
            "{resolved:?}"
        );
    }

    #[test]
    fn read_inputs_parent_url_literal_does_not_name_an_unrelated_file_of_the_package() {
        let resolved = resolved_package_files(&["../"], &[]);
        assert!(!resolved.contains(&"pkg/src/unrelated.ts"), "{resolved:?}");
        assert!(
            !resolved.contains(&"pkg/fixtures/data.json"),
            "{resolved:?}"
        );
    }

    const MODULE_PATHS: [&str; 7] = [
        "pkg/package.json",
        "pkg/src/infra/migrations.ts",
        "pkg/src/service/paths.ts",
        "pkg/src/other.ts",
        "pkg/db/migrations/0001_init.sql",
        "pkg/db/migrations/0002_x.sql",
        "pkg/presets/recipes/presets.json",
    ];

    fn module_targets(path: &str, anchored: &[&str], unanchored: &[&str]) -> Vec<&'static str> {
        let resolver = Resolver {
            snapshot_configs: Vec::new(),
            index: PathIndex::new(
                MODULE_PATHS
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&[]),
            compiled: CompiledOutputMap::default(),
            root: std::path::Path::new(""),
            vfs: &soll_core::vfs::OsFs,
        };
        let module = ModuleInputs {
            module: file_id(
                MODULE_PATHS
                    .iter()
                    .position(|p| *p == path)
                    .expect("a path"),
            ),
            path,
            anchored: anchored.to_vec(),
            unanchored: unanchored.to_vec(),
        };
        let mut scratch = Scratch::default();
        resolver.resolve_module(&module, "pkg", &mut scratch);
        let mut found: Vec<&'static str> = scratch
            .unique
            .iter()
            .map(|id| MODULE_PATHS[id.0 .0 as usize - 1])
            .collect();
        found.sort_unstable();
        found
    }

    #[test]
    fn read_inputs_module_anchored_literal_names_the_files_under_a_directory() {
        assert_eq!(
            module_targets("pkg/src/infra/migrations.ts", &["../../db/migrations"], &[]),
            [
                "pkg/db/migrations/0001_init.sql",
                "pkg/db/migrations/0002_x.sql"
            ]
        );
    }

    #[test]
    fn read_inputs_module_unanchored_literal_resolves_against_the_package_root() {
        assert_eq!(
            module_targets("pkg/src/service/paths.ts", &[], &["../presets/recipes"]),
            ["pkg/presets/recipes/presets.json"]
        );
    }

    #[test]
    fn read_inputs_module_anchored_literal_does_not_resolve_against_the_package_root() {
        assert!(
            module_targets("pkg/src/service/paths.ts", &["../presets/recipes"], &[]).is_empty()
        );
    }

    #[test]
    fn read_inputs_module_literal_of_a_directory_that_holds_the_module_gives_no_edge() {
        for literal in ["..", "../..", "../../src", "../../src/", "../infra", "."] {
            assert!(
                module_targets("pkg/src/infra/migrations.ts", &[literal], &[literal]).is_empty(),
                "{literal}"
            );
        }
    }

    #[test]
    fn read_inputs_module_literal_without_a_slash_names_an_exact_file_only() {
        assert!(module_targets("pkg/src/service/paths.ts", &["db"], &["db", "presets"]).is_empty());
        assert_eq!(
            module_targets("pkg/src/service/paths.ts", &["../other.ts"], &[]),
            ["pkg/src/other.ts"]
        );
        assert_eq!(
            module_targets("pkg/src/service/paths.ts", &[], &["package.json"]),
            ["pkg/package.json"]
        );
    }

    #[test]
    fn read_inputs_module_literal_that_cannot_resolve_gives_no_edge() {
        assert!(module_targets(
            "pkg/src/service/paths.ts",
            &["/abs/db", "https://example.invalid/db", ""],
            &["../../../../../x", "nope/never"]
        )
        .is_empty());
    }

    #[test]
    fn read_inputs_without_leading_parents_strips_only_the_leading_segments() {
        assert_eq!(without_leading_parents("../../a/../b"), "a/../b");
        assert_eq!(without_leading_parents("./../a"), "a");
        assert_eq!(without_leading_parents("../.."), "");
        assert_eq!(without_leading_parents("a/b"), "a/b");
    }
    fn package_list(names: &[(&str, &str)]) -> Vec<(String, String)> {
        names
            .iter()
            .map(|(name, path)| (name.to_string(), path.to_string()))
            .collect()
    }

    fn matches_at_every_slash<'a, 'l>(
        packages: &'a [(String, String)],
        literal: &'l str,
    ) -> Vec<(usize, &'a str, &'l str)> {
        let mut matches: Vec<(usize, &'a str, &'l str)> = literal
            .bytes()
            .enumerate()
            .filter(|(_, byte)| *byte == b'/')
            .flat_map(|(position, _)| {
                packages
                    .iter()
                    .enumerate()
                    .filter(move |(_, (name, _))| name.as_str() == &literal[..position])
                    .map(move |(index, (_, path))| (index, path.as_str(), &literal[position + 1..]))
            })
            .collect();
        matches.sort_by_key(|(index, _, _)| *index);
        matches
    }

    #[test]
    fn read_inputs_package_names_match_the_same_packages_as_a_check_at_every_slash() {
        let packages = package_list(&[
            ("b", "packages/b"),
            ("@scope/a", "packages/a"),
            ("@scope/a-longer-name", "packages/long"),
            ("b", "packages/b-copy"),
        ]);
        let names = PackageNames::new(&packages);
        for literal in [
            "",
            "b",
            "b/",
            "b/data.json",
            "b/c/d",
            "@scope/a",
            "@scope/a/",
            "@scope/a/fixtures/x.json",
            "@scope/a-longer-name",
            "@scope/a-longer-name/",
            "@scope/a-longer-name/data/x",
            "@scope/a-longer-name-and-more/x",
            "nope/b/c",
            "/b/c",
        ] {
            assert_eq!(
                names.matches(literal),
                matches_at_every_slash(&packages, literal),
                "literal {literal:?}"
            );
        }
    }

    #[test]
    fn read_inputs_package_names_match_a_long_literal_with_many_slashes() {
        let packages = package_list(&[("b", "packages/b"), ("@scope/a", "packages/a")]);
        let names = PackageNames::new(&packages);
        let tail = "x/".repeat(500_000);
        let unmatched = format!("a/{tail}");
        let matched = format!("@scope/a/{tail}");

        assert!(names.matches(&unmatched).is_empty());
        assert_eq!(
            names.matches(&matched),
            vec![(1, "packages/a", tail.as_str())]
        );
    }
}
