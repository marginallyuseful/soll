//! `TestInputsReducer` adds edges from a test to the files that it reads.

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use soll_core::FileId;
use soll_facts::custom::test_inputs::{TEST_INPUT_LITERALS, TEST_SCANS_PACKAGE};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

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

struct TestInputs {
    test: FileId,
    path: String,
    literals: Vec<String>,
    scans_package: bool,
}

fn normalize(base: &str, literal: &str) -> Option<String> {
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

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn contains(directory: &str, path: &str) -> bool {
    directory.is_empty() || path == directory || path.starts_with(&format!("{directory}/"))
}

struct Files<'a> {
    by_path: &'a BTreeMap<String, FileId>,
}

impl Files<'_> {
    fn under(&self, directory: &str) -> Vec<FileId> {
        if directory.is_empty() {
            return self.by_path.values().copied().collect();
        }
        let prefix = format!("{directory}/");
        self.by_path
            .range(prefix.clone()..)
            .take_while(|(path, _)| path.starts_with(&prefix))
            .map(|(_, id)| *id)
            .collect()
    }

    fn targets(&self, candidate: &str, package: &str, exact_only: bool) -> Vec<FileId> {
        if let Some(id) = self.by_path.get(candidate) {
            return vec![*id];
        }
        if exact_only {
            return Vec::new();
        }
        if contains(candidate, package) && candidate != package {
            return Vec::new();
        }
        self.under(candidate)
    }
}

impl GraphReducer for TestInputsReducer {
    fn name(&self) -> &str {
        "TestInputs"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let tests: Vec<TestInputs> = ctx
            .graph
            .nodes()
            .filter_map(|node| {
                let literals = node
                    .annotations
                    .get(&TEST_INPUT_LITERALS)
                    .unwrap_or_default();
                let scans_package = node
                    .annotations
                    .get(&TEST_SCANS_PACKAGE)
                    .unwrap_or_default();
                (!literals.is_empty() || scans_package).then(|| TestInputs {
                    test: node.file_id,
                    path: node.path.as_str().to_string(),
                    literals,
                    scans_package,
                })
            })
            .collect();
        drop_literals(ctx);
        if tests.is_empty() {
            return;
        }
        let by_path: BTreeMap<String, FileId> = ctx
            .graph
            .nodes()
            .map(|node| (node.path.as_str().to_string(), node.file_id))
            .collect();
        let files = Files { by_path: &by_path };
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

        let mut edges = Vec::new();
        for test in &tests {
            let directory = parent(&test.path);
            let package = package_root(ctx, directory);
            let mut targets: Vec<FileId> = Vec::new();
            for literal in &test.literals {
                if literal.is_empty() || literal.starts_with('/') || literal.contains("://") {
                    continue;
                }
                let mut candidates: Vec<String> = [directory, package.as_str(), ""]
                    .iter()
                    .filter_map(|base| normalize(base, literal))
                    .collect();
                for (name, path) in &packages {
                    if let Some(rest) = literal.strip_prefix(&format!("{name}/")) {
                        candidates.extend(normalize(path, rest));
                    }
                }
                let exact_only = !literal.contains('/');
                for candidate in candidates.iter().filter(|candidate| !candidate.is_empty()) {
                    targets.extend(files.targets(candidate, &package, exact_only));
                }
            }
            if test.scans_package {
                let scope = if package.is_empty() {
                    directory
                } else {
                    package.as_str()
                };
                targets.extend(files.under(scope));
            }
            let mut seen = FxHashSet::default();
            edges.extend(
                targets
                    .into_iter()
                    .filter(|target| *target != test.test && seen.insert(*target))
                    .map(|target| FileEdge {
                        from: test.test,
                        to: target,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                        raw_specifier: None,
                    }),
            );
        }
        for edge in edges {
            ctx.graph.add_edge(edge);
        }
    }
}

fn drop_literals(ctx: &mut ReducerContext<'_>) {
    let carriers: Vec<FileId> = ctx
        .graph
        .nodes()
        .filter(|node| node.annotations.has(&TEST_INPUT_LITERALS))
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&TEST_INPUT_LITERALS);
        }
    }
}

fn package_root(ctx: &ReducerContext<'_>, directory: &str) -> String {
    let mut current = directory;
    loop {
        if ctx
            .vfs
            .is_file(&ctx.root.join(current).join("package.json"))
        {
            return current.to_string();
        }
        if current.is_empty() {
            return String::new();
        }
        current = parent(current);
    }
}

#[cfg(test)]
mod tests {
    use soll_core::InternId;

    use super::*;

    #[test]
    fn test_inputs_normalize_resolves_parent_segments() {
        assert_eq!(
            normalize("packages/ui/test", "../MARKS.md").as_deref(),
            Some("packages/ui/MARKS.md")
        );
        assert_eq!(normalize("", "../x"), None);
    }

    #[test]
    fn test_inputs_targets_of_a_bare_word_are_an_exact_file_only() {
        let mut by_path: BTreeMap<String, FileId> = BTreeMap::new();
        by_path.insert("docs/guide.md".to_string(), FileId::new(InternId(1)));
        by_path.insert("Makefile".to_string(), FileId::new(InternId(2)));
        let files = Files { by_path: &by_path };
        assert!(files.targets("docs", "", true).is_empty());
        assert_eq!(files.targets("docs", "", false).len(), 1);
        assert_eq!(files.targets("Makefile", "", true).len(), 1);
    }

    #[test]
    fn test_inputs_targets_skip_an_ancestor_of_the_package() {
        let by_path: BTreeMap<String, FileId> = BTreeMap::new();
        let files = Files { by_path: &by_path };
        assert!(files.targets("packages", "packages/ui", false).is_empty());
    }
}
