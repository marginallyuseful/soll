//! Library component of `cargo nextest-soll`.
//!
//! Exposes the filter composition logic as a testable pure function.
//! The binary entry point in `main.rs` uses this to build the nextest
//! filter expression from soll graph annotations.

use std::collections::HashSet;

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
/// Returns `None` when no fragments remain after filtering (the caller should
/// run the full test suite).
pub fn compose_nextest_filter(fragments: &[FilterFragment], exclude: &[String]) -> Option<String> {
    let exclude_set: HashSet<&str> = exclude.iter().map(String::as_str).collect();

    // Filter out excluded packages.
    let remaining: Vec<&FilterFragment> = fragments
        .iter()
        .filter(|f| !exclude_set.contains(f.package.as_str()))
        .collect();

    if remaining.is_empty() {
        return None;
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
        return None;
    }

    // Deduplicate identical filter strings and sort for determinism.
    let mut unique: Vec<&str> = deduped
        .into_iter()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unique.sort();

    Some(unique.join(" | "))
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
