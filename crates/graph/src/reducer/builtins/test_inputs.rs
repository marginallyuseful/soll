//! `TestInputsReducer` adds edges from a test to the files that it reads.

use std::sync::OnceLock;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::FileId;
use soll_facts::custom::test_inputs::{TEST_INPUT_LITERALS, TEST_SCANS_PACKAGE};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// Adds a [`EdgeKind::Resolved`] edge from a test to each file that a path
/// literal of the test names, and to each file under a directory that a path
/// literal names.
///
/// A literal resolves against the directory of the test, the package root of
/// the test, the repository root and the workspace package names. A literal
/// without a `/` resolves to an exact file only, never to a directory. A test that
/// scans or reads a path that is not a literal depends on each file of its
/// package, or on each file of its own directory tree when the package root is
/// the repository root.
///
/// The reducer removes [`TEST_INPUT_LITERALS`] from each node after it reads
/// them, so the graph cache and the output of `soll affected` never carry
/// them. The fact blobs keep them for each build that runs the reducers.
#[derive(Debug, Default)]
pub struct TestInputsReducer;

impl TestInputsReducer {
    /// Creates a new `TestInputsReducer`.
    pub fn new() -> Self {
        Self
    }
}

struct TestInputs<'a> {
    test: FileId,
    path: &'a str,
    literals: Vec<&'a str>,
    scans_package: bool,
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

    fn under(&self, directory: &str, targets: &mut Vec<FileId>) {
        if directory.is_empty() {
            targets.extend(self.sorted().iter().map(|(_, id)| *id));
            return;
        }
        if !self.directories.contains(directory) {
            return;
        }
        let prefix = format!("{directory}/");
        let sorted = self.sorted();
        let start = sorted.partition_point(|(path, _)| *path < prefix.as_str());
        targets.extend(
            sorted[start..]
                .iter()
                .take_while(|(path, _)| path.starts_with(&prefix))
                .map(|(_, id)| *id),
        );
    }

    fn targets(&self, candidate: &str, package: &str, exact_only: bool, targets: &mut Vec<FileId>) {
        if candidate.is_empty() || candidate.len() > self.longest {
            return;
        }
        if let Some(id) = self.exact.get(candidate) {
            targets.push(*id);
            return;
        }
        if exact_only {
            return;
        }
        if contains(candidate, package) && candidate != package {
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
        Self { by_name }
    }

    fn matches<'l>(&self, literal: &'l str) -> Vec<(usize, &'a str, &'l str)> {
        let mut matches = Vec::new();
        if self.by_name.is_empty() {
            return matches;
        }
        for (position, byte) in literal.bytes().enumerate() {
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

struct Resolver<'a> {
    index: PathIndex<'a>,
    packages: PackageNames<'a>,
}

#[derive(Default)]
struct Scratch {
    buffer: String,
    raw: Vec<FileId>,
    seen: FxHashSet<FileId>,
    unique: Vec<FileId>,
}

impl Resolver<'_> {
    fn resolve_literal(
        &self,
        literal: &str,
        directory: &str,
        package: &str,
        buffer: &mut String,
        raw: &mut Vec<FileId>,
    ) {
        if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
            return;
        }
        let exact_only = !literal.contains('/');
        if self.index.may_name(literal) {
            for base in [directory, package, ""] {
                if normalize_into(buffer, base, literal) {
                    self.index.targets(buffer, package, exact_only, raw);
                }
            }
        }
        if exact_only {
            return;
        }
        for (_, path, rest) in self.packages.matches(literal) {
            if normalize_into(buffer, path, rest) {
                self.index.targets(buffer, package, false, raw);
            }
        }
    }

    fn resolve(&self, test: &TestInputs<'_>, package: &str, scratch: &mut Scratch) {
        let directory = parent(test.path);
        scratch.raw.clear();
        for literal in &test.literals {
            self.resolve_literal(
                literal,
                directory,
                package,
                &mut scratch.buffer,
                &mut scratch.raw,
            );
        }
        if test.scans_package {
            let scope = if package.is_empty() {
                directory
            } else {
                package
            };
            self.index.under(scope, &mut scratch.raw);
        }
        scratch.seen.clear();
        scratch.unique.clear();
        for target in &scratch.raw {
            if *target != test.test && scratch.seen.insert(*target) {
                scratch.unique.push(*target);
            }
        }
    }
}

impl GraphReducer for TestInputsReducer {
    fn name(&self) -> &str {
        "TestInputs"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let edges = build_edges(ctx);
        drop_literals(ctx);
        for edge in edges.into_iter().flatten() {
            ctx.graph.add_edge(edge);
        }
    }
}

fn package_roots<'a>(
    ctx: &ReducerContext<'_>,
    tests: &[TestInputs<'a>],
) -> FxHashMap<&'a str, String> {
    let mut roots: FxHashMap<&str, String> = FxHashMap::default();
    for test in tests {
        let mut visited: Vec<&str> = Vec::new();
        let mut current = parent(test.path);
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

fn build_edges(ctx: &ReducerContext<'_>) -> Vec<Vec<FileEdge>> {
    let nodes: Vec<&FileNode> = ctx.graph.nodes_by_path().collect();
    let tests: Vec<TestInputs<'_>> = nodes
        .par_iter()
        .filter_map(|node| {
            let literals = node
                .annotations
                .get_strs(&TEST_INPUT_LITERALS)
                .unwrap_or_default();
            let scans_package = node
                .annotations
                .get(&TEST_SCANS_PACKAGE)
                .unwrap_or_default();
            (!literals.is_empty() || scans_package).then(|| TestInputs {
                test: node.file_id,
                path: node.path.as_str(),
                literals,
                scans_package,
            })
        })
        .collect();
    if tests.is_empty() {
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
    let resolver = Resolver {
        index: PathIndex::new(nodes.iter().map(|node| (node.path.as_str(), node.file_id))),
        packages: PackageNames::new(&packages),
    };
    let roots = package_roots(ctx, &tests);
    tests
        .par_iter()
        .map_init(Scratch::default, |scratch, test| {
            let package = roots[parent(test.path)].as_str();
            resolver.resolve(test, package, scratch);
            scratch
                .unique
                .iter()
                .map(|target| FileEdge {
                    from: test.test,
                    to: *target,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                })
                .collect()
        })
        .collect()
}

fn drop_literals(ctx: &mut ReducerContext<'_>) {
    let carriers: Vec<FileId> = ctx
        .graph
        .nodes_by_path()
        .filter(|node| node.annotations.has(&TEST_INPUT_LITERALS))
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&TEST_INPUT_LITERALS);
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
    ) -> Vec<FileId> {
        if let Some(id) = by_path.get(candidate) {
            return vec![*id];
        }
        if exact_only {
            return Vec::new();
        }
        if reference_contains(candidate, package) && candidate != package {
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
            for candidate in candidates.iter().filter(|candidate| !candidate.is_empty()) {
                targets.extend(reference_targets(by_path, candidate, package, exact_only));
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
    fn test_inputs_resolver_equals_the_per_literal_reference_for_every_literal() {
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
            index: PathIndex::new(
                PATHS
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&packages),
        };
        let literals = literals();
        let mut scratch = Scratch::default();
        let mut resolved = 0;
        for (path, package) in CONTEXTS {
            for literal in &literals {
                let test = TestInputs {
                    test: file_id(PATHS.len()),
                    path,
                    literals: vec![literal.as_str()],
                    scans_package: false,
                };
                resolver.resolve(&test, package, &mut scratch);
                let expected = reference_resolve(&by_path, &packages, &test, package);
                assert_eq!(scratch.unique, expected, "{path} {literal:?}");
                resolved += usize::from(!expected.is_empty());
            }
            let scan = TestInputs {
                test: file_id(PATHS.len()),
                path,
                literals: Vec::new(),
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
    fn test_inputs_resolver_equals_the_reference_for_many_literals_of_one_test() {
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
            index: PathIndex::new(
                PATHS
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (*path, file_id(index))),
            ),
            packages: PackageNames::new(&packages),
        };
        let literals = literals();
        let mut scratch = Scratch::default();
        for (path, package) in CONTEXTS {
            for chunk in literals.chunks(37) {
                let test = TestInputs {
                    test: file_id(PATHS.len()),
                    path,
                    literals: chunk.iter().map(String::as_str).collect(),
                    scans_package: false,
                };
                resolver.resolve(&test, package, &mut scratch);
                let expected = reference_resolve(&by_path, &packages, &test, package);
                assert_eq!(scratch.unique, expected, "{path}");
            }
        }
    }

    #[test]
    fn test_inputs_names_of_equal_the_directories_and_segments_of_each_path() {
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
    fn test_inputs_normalize_resolves_parent_segments() {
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
    fn test_inputs_targets_of_a_bare_word_are_an_exact_file_only() {
        let index =
            PathIndex::new([("docs/guide.md", file_id(0)), ("Makefile", file_id(1))].into_iter());
        let mut targets = Vec::new();
        index.targets("docs", "", true, &mut targets);
        assert!(targets.is_empty());
        index.targets("docs", "", false, &mut targets);
        assert_eq!(targets, vec![file_id(0)]);
        targets.clear();
        index.targets("Makefile", "", true, &mut targets);
        assert_eq!(targets, vec![file_id(1)]);
    }

    #[test]
    fn test_inputs_targets_skip_an_ancestor_of_the_package() {
        let index = PathIndex::new([("packages/ui/a.ts", file_id(0))].into_iter());
        let mut targets = Vec::new();
        index.targets("packages", "packages/ui", false, &mut targets);
        assert!(targets.is_empty());
    }

    #[test]
    fn test_inputs_targets_skip_a_candidate_longer_than_any_path() {
        let index = PathIndex::new([("a/b.ts", file_id(0))].into_iter());
        let mut targets = Vec::new();
        index.targets("a/b.ts/c.ts", "", false, &mut targets);
        assert!(targets.is_empty());
        index.targets("a/b.ts", "", false, &mut targets);
        assert_eq!(targets, vec![file_id(0)]);
    }

    #[test]
    fn test_inputs_may_name_rejects_a_literal_whose_last_segment_is_in_no_path() {
        let index = PathIndex::new([("docs/guide.md", file_id(0))].into_iter());
        assert!(index.may_name("guide.md"));
        assert!(index.may_name("x/docs/"));
        assert!(index.may_name("../.."));
        assert!(!index.may_name("label-0123"));
        assert!(!index.may_name("docs/other.md"));
    }
}
