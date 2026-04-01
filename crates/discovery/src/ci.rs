//! CI environment detection.
//!
//! Provides [`is_ci`] to determine whether the current process is running
//! inside a continuous integration system. Used by [`DiscoveryMode::Auto`]
//! to choose between tracked-only (CI) and all-files (local) strategies.

/// Returns `true` when running in a known CI environment.
///
/// Checks the following environment variables (any set and non-empty means CI):
/// `CI`, `GITHUB_ACTIONS`, `GITLAB_CI`, `JENKINS_URL`, `CIRCLECI`,
/// `TRAVIS`, `BUILDKITE`, `CODEBUILD_BUILD_ID`, `TF_BUILD`.
///
/// This covers the major CI providers. The check is intentionally simple:
/// if any of these variables is present and non-empty, we assume CI.
pub fn is_ci() -> bool {
    const CI_VARS: &[&str] = &[
        "CI",
        "GITHUB_ACTIONS",
        "GITLAB_CI",
        "JENKINS_URL",
        "CIRCLECI",
        "TRAVIS",
        "BUILDKITE",
        "CODEBUILD_BUILD_ID",
        "TF_BUILD",
    ];

    CI_VARS
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|v| !v.is_empty()))
}
