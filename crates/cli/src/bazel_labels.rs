//! Bazel labels for the affected test files.
//!
//! Maps each affected test file to the label of its nearest Bazel package,
//! for `soll affected --format bazel-labels`.

use std::collections::{BTreeSet, HashMap};

use soll_graph::reducer::builtins::jest_config::might_be_test_file;

/// The label that selects every target of the workspace.
pub const WORKSPACE_LABEL: &str = "//...";

/// The Bazel labels that cover a set of affected test files.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BazelLabels {
    /// One `//dir:all` label per package that holds an affected test file,
    /// sorted and without duplicates. The root package is `//:all`.
    pub labels: BTreeSet<String>,
    /// The number of affected test files that have no Bazel package.
    pub unpackaged: usize,
}

/// Maps root-relative `paths` to the labels of their Bazel packages.
///
/// A path counts as a test file when [`might_be_test_file`] accepts it.
/// `is_package_dir` receives a root-relative directory, with `""` for the
/// root, and tells whether it has a `BUILD` or `BUILD.bazel` file. The
/// answer for each directory is computed once.
pub fn bazel_labels<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    is_package_dir: &dyn Fn(&str) -> bool,
) -> BazelLabels {
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    let mut result = BazelLabels::default();
    for path in paths.into_iter().filter(|path| might_be_test_file(path)) {
        match nearest_package(parent_dir(path), &mut cache, is_package_dir) {
            Some(package) => {
                result.labels.insert(label_of(&package));
            }
            None => result.unpackaged += 1,
        }
    }
    result
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn label_of(package: &str) -> String {
    format!("//{package}:all")
}

fn nearest_package(
    start: &str,
    cache: &mut HashMap<String, Option<String>>,
    is_package_dir: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let mut visited = Vec::new();
    let mut directory = start;
    let found = loop {
        if let Some(known) = cache.get(directory) {
            break known.clone();
        }
        visited.push(directory);
        if is_package_dir(directory) {
            break Some(directory.to_string());
        }
        if directory.is_empty() {
            break None;
        }
        directory = parent_dir(directory);
    };
    for visited_directory in visited {
        cache.insert(visited_directory.to_string(), found.clone());
    }
    found
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn packages<'a>(dirs: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |dir| dirs.contains(&dir)
    }

    fn labels_of(result: &BazelLabels) -> Vec<&str> {
        result.labels.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_test_file_maps_to_its_nearest_ancestor_package() {
        let result = bazel_labels(["pkg/a/deep/x.test.ts"], &packages(&["pkg", "pkg/a"]));
        assert_eq!(labels_of(&result), vec!["//pkg/a:all"]);
    }

    #[test]
    fn the_root_package_has_the_label_double_slash_colon_all() {
        let result = bazel_labels(["x.test.ts", "pkg/y.test.ts"], &packages(&[""]));
        assert_eq!(labels_of(&result), vec!["//:all"]);
    }

    #[test]
    fn a_file_that_is_not_a_test_file_gives_the_label_of_its_package() {
        let result = bazel_labels(["pkg/a/lib.ts"], &packages(&["pkg/a"]));
        assert_eq!(labels_of(&result), vec!["//pkg/a:all"]);
        assert_eq!(result.unpackaged, 0);
    }

    #[test]
    fn files_of_every_language_give_the_label_of_their_package() {
        let result = bazel_labels(
            [
                "pkg/a/tests/foo.rs",
                "pkg/b/FooTest.kt",
                "pkg/c/FooTest.php",
                "pkg/d/tests/test_x.py",
            ],
            &packages(&["pkg/a", "pkg/b", "pkg/c", "pkg/d"]),
        );
        assert_eq!(
            labels_of(&result),
            vec!["//pkg/a:all", "//pkg/b:all", "//pkg/c:all", "//pkg/d:all"]
        );
        assert_eq!(result.unpackaged, 0);
    }

    #[test]
    fn a_file_outside_every_package_is_counted() {
        let result = bazel_labels(
            ["tests/a.test.ts", "lib/b.ts", "tools/c.rs", "pkg/c.spec.ts"],
            &packages(&["pkg"]),
        );
        assert_eq!(labels_of(&result), vec!["//pkg:all"]);
        assert_eq!(result.unpackaged, 3);
    }

    #[test]
    fn the_package_check_runs_once_per_directory() {
        let calls = Cell::new(0);
        let counting = |dir: &str| {
            calls.set(calls.get() + 1);
            dir == "pkg"
        };
        bazel_labels(
            [
                "pkg/a/x.test.ts",
                "pkg/a/y.test.ts",
                "pkg/a/z.test.ts",
                "pkg/b/w.test.ts",
            ],
            &counting,
        );
        assert_eq!(calls.get(), 3);
    }
}
