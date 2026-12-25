//! Library component of `cargo nextest-soll`.
//!
//! Exposes the filter composition logic as a testable pure function.
//! The binary entry point in `main.rs` uses this to build the nextest
//! filter expression from soll graph annotations.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

/// The action nextest-soll should take based on filter composition results.
///
/// Distinguishes between "run selectively" and "skip entirely." This prevents
/// callers from conflating "no affected targets" with "run the full suite" —
/// the full-suite fallback is reserved for pipeline errors only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunDecision {
    /// Run nextest with the composed filter expression.
    Selective(String),
    /// No affected test targets remain after filtering — skip nextest entirely.
    Skip,
}

/// A single nextest filter fragment extracted from a graph node annotation.
///
/// Carries the package name (for deduplication and exclusion) alongside the
/// raw filter expression string. Package names are used to implement
/// whole-package deduplication and `--exclude` filtering.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterFragment {
    /// Cargo package name extracted from the filter (e.g. `"soll-parser"`).
    pub package: String,
    /// Full nextest filter expression (e.g. `"package(soll-parser) & test(/^rust::/)"``).
    pub filter: String,
}

/// Composes a single nextest filter expression from a list of fragments.
///
/// Applies two transformations:
/// 1. **Exclude filtering**: drops fragments whose package is in `exclude`.
/// 2. **Whole-package deduplication**: if a bare `package(X)` fragment exists,
///    drops all more-specific fragments like `package(X) & test(...)` or
///    `package(X) & binary(...)` for the same package.
///
/// Returns [`RunDecision::Skip`] when no fragments remain after filtering,
/// meaning no test targets are affected and nextest should be skipped entirely.
pub fn compose_nextest_filter(fragments: &[FilterFragment], exclude: &[String]) -> RunDecision {
    let exclude_set: HashSet<&str> = exclude.iter().map(String::as_str).collect();

    // Filter out excluded packages.
    let remaining: Vec<&FilterFragment> = fragments
        .iter()
        .filter(|f| !exclude_set.contains(f.package.as_str()))
        .collect();

    if remaining.is_empty() {
        return RunDecision::Skip;
    }

    // Detect whole-package fragments (bare `package(X)` without `& ...`).
    let whole_packages: HashSet<&str> = remaining
        .iter()
        .filter(|f| is_whole_package_filter(&f.filter))
        .map(|f| f.package.as_str())
        .collect();

    // Deduplicate: drop specific fragments when a whole-package filter exists.
    let deduped: Vec<&str> = remaining
        .iter()
        .filter(|f| {
            if is_whole_package_filter(&f.filter) {
                true
            } else {
                // Keep only if no whole-package filter exists for this package.
                !whole_packages.contains(f.package.as_str())
            }
        })
        .map(|f| f.filter.as_str())
        .collect();

    if deduped.is_empty() {
        return RunDecision::Skip;
    }

    // Deduplicate identical filter strings and sort for determinism.
    let mut unique: Vec<&str> = deduped
        .into_iter()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unique.sort();

    RunDecision::Selective(unique.join(" | "))
}

/// Returns `true` if a filter is a bare whole-package filter like `"package(X)"`.
///
/// A whole-package filter contains only the `package(...)` clause with no
/// additional `&` conditions. When present, more-specific filters for the
/// same package are redundant and can be dropped.
fn is_whole_package_filter(filter: &str) -> bool {
    filter.starts_with("package(") && !filter.contains('&')
}

/// Extracts the package name from a nextest filter expression.
///
/// Parses `"package(NAME) ..."` to return `Some("NAME")`. Returns `None`
/// if the filter doesn't start with `package(`.
pub fn extract_package_name(filter: &str) -> Option<String> {
    let rest = filter.strip_prefix("package(")?;
    let end = rest.find(')')?;
    Some(rest[..end].to_owned())
}

pub fn filter_packages(filter: &str) -> BTreeSet<&str> {
    filter
        .split("package(")
        .skip(1)
        .filter_map(|rest| rest.split_once(')').map(|(name, _)| name))
        .collect()
}

pub fn package_spec(dir: &Path, name: &str) -> String {
    let path = dir
        .to_string_lossy()
        .replace('\\', "/")
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F");
    let separator = if path.starts_with('/') { "" } else { "/" };
    format!("path+file://{separator}{path}#{name}")
}

fn has_short_flag(arg: &str, flag: char) -> bool {
    arg.strip_prefix('-')
        .is_some_and(|flags| flags.trim_start_matches(['r', 'v']).starts_with(flag))
}

const ARGS_THAT_NEED_EVERY_PACKAGE: [&str; 12] = [
    "--features",
    "--lib",
    "--bin",
    "--bins",
    "--test",
    "--tests",
    "--example",
    "--examples",
    "--bench",
    "--benches",
    "--filterset",
    "--filter-expr",
];

pub fn needs_every_package(nextest_args: &[String]) -> bool {
    nextest_args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| {
            let name = arg.split_once('=').map_or(arg.as_str(), |(name, _)| name);
            ARGS_THAT_NEED_EVERY_PACKAGE.contains(&name)
                || has_short_flag(arg, 'F')
                || has_short_flag(arg, 'E')
        })
}

pub fn user_chose_packages(nextest_args: &[String], root: &Path) -> bool {
    let mut args = nextest_args
        .iter()
        .map(String::as_str)
        .take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let chose = match arg {
            "--manifest-path" => args
                .next()
                .is_some_and(|path| names_other_manifest(path, root)),
            _ => match arg.strip_prefix("--manifest-path=") {
                Some(path) => names_other_manifest(path, root),
                None => {
                    has_short_flag(arg, 'p')
                        || matches!(arg, "--package" | "--workspace" | "--all")
                        || arg.starts_with("--package=")
                }
            },
        };
        if chose {
            return true;
        }
    }
    false
}

fn names_other_manifest(path: &str, root: &Path) -> bool {
    let own = root.join("Cargo.toml");
    match (root.join(path).canonicalize(), own.canonicalize()) {
        (Ok(named), Ok(own)) => named != own,
        _ => true,
    }
}

#[cfg(test)]
mod package_tests {
    use super::*;

    #[test]
    fn every_package_of_a_filter_is_in_the_package_list() {
        let filter = "package(a) & test(/^x::/) | package(b-c) | package(a) & binary(it)";

        assert_eq!(
            filter_packages(filter).into_iter().collect::<Vec<_>>(),
            ["a", "b-c"]
        );
    }

    #[test]
    fn a_package_spec_encodes_the_characters_that_a_url_reserves() {
        assert_eq!(
            package_spec(Path::new("/a b/c#d"), "m"),
            "path+file:///a%20b/c%23d#m"
        );
    }
}
