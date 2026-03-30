//! Pinned git-clone fixtures and per-repo expected-value specs.
//!
//! [`RepoFixture`] manages a single cached repository clone; [`RepoSpec`] captures
//! the assertions and constraints that `run_standard_suite` will verify against it.

use std::path::{Path, PathBuf};
use std::process::Command;

use fs2::FileExt;

/// A pinned clone of a remote git repository used as an integration-test fixture.
///
/// Call [`RepoFixture::ensure`] to obtain an instance.  The clone is placed under
/// `<workspace-root>/.repo-cache/<name>/` and is reused across test runs.
/// All integration tests that hold a `RepoFixture` must be `#[ignore]` so that
/// they only run when explicitly enabled with `--run-ignored`.
pub struct RepoFixture {
    /// Short slug used as the cache directory name (e.g. `"effect-ts"`).
    pub name: &'static str,
    /// HTTPS URL of the remote repository to clone.
    pub url: &'static str,
    /// Commit SHA or branch ref to pin the clone to.
    pub commit: &'static str,
    /// Absolute path to the cloned repository root on disk.
    pub root: PathBuf,
    /// Optional gh CLI account name to switch to before cloning private repos.
    ///
    /// When set, the harness runs `gh auth switch --user <account>` and uses
    /// `gh repo clone` instead of `git clone`.
    pub gh_account: Option<&'static str>,
}

impl RepoFixture {
    /// Ensures the repository is cloned and checked out at the pinned commit.
    ///
    /// - If `<cache>/<name>/` does not exist: performs a blobless `git clone` then
    ///   `git checkout <commit>`.
    /// - If the directory already exists: checks `git rev-parse HEAD`; updates to
    ///   `commit` via `git fetch` + `git checkout` only when necessary.
    ///
    /// # Panics
    ///
    /// Panics if `git` is unavailable on `PATH`, if the clone fails, or if the
    /// checkout fails — each with a message that includes the failing command.
    pub fn ensure(name: &'static str, url: &'static str, commit: &'static str) -> Self {
        let cache_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("CARGO_MANIFEST_DIR has no parent")
            .parent()
            .expect("CARGO_MANIFEST_DIR grandparent missing")
            .join(".repo-cache");

        std::fs::create_dir_all(&cache_root).unwrap_or_else(|e| {
            panic!(
                "failed to create repo cache dir {}: {e}",
                cache_root.display()
            )
        });

        let root = cache_root.join(name);

        // Acquire a per-repo file lock to prevent TOCTOU races when nextest
        // runs multiple test processes in parallel.
        let lock_path = cache_root.join(format!("{name}.lock"));
        let lock_file = std::fs::File::create(&lock_path)
            .unwrap_or_else(|e| panic!("failed to create lock file {}: {e}", lock_path.display()));
        lock_file
            .lock_exclusive()
            .unwrap_or_else(|e| panic!("failed to acquire lock on {}: {e}", lock_path.display()));

        if !root.exists() {
            Self::clone_at(url, commit, &root);
        } else {
            Self::ensure_at_commit(commit, &root);
        }

        // Lock released on `lock_file` drop.

        RepoFixture {
            name,
            url,
            commit,
            root,
            gh_account: None,
        }
    }

    /// Like [`RepoFixture::ensure`], but switches to the given `gh` CLI account
    /// before cloning via `gh repo clone` instead of `git clone`.
    ///
    /// Use this for private repositories that require authentication through a
    /// specific GitHub account. The account name corresponds to a `gh auth login`
    /// profile (e.g. `"mario-nebl_personio"`).
    pub fn ensure_with_gh(
        name: &'static str,
        url: &'static str,
        commit: &'static str,
        gh_account: &'static str,
    ) -> Self {
        let cache_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("CARGO_MANIFEST_DIR has no parent")
            .parent()
            .expect("CARGO_MANIFEST_DIR grandparent missing")
            .join(".repo-cache");

        std::fs::create_dir_all(&cache_root).unwrap_or_else(|e| {
            panic!(
                "failed to create repo cache dir {}: {e}",
                cache_root.display()
            )
        });

        let root = cache_root.join(name);

        // Acquire a per-repo file lock to prevent TOCTOU races when nextest
        // runs multiple test processes in parallel.
        let lock_path = cache_root.join(format!("{name}.lock"));
        let lock_file = std::fs::File::create(&lock_path)
            .unwrap_or_else(|e| panic!("failed to create lock file {}: {e}", lock_path.display()));
        lock_file
            .lock_exclusive()
            .unwrap_or_else(|e| panic!("failed to acquire lock on {}: {e}", lock_path.display()));

        if !root.exists() {
            Self::gh_clone_at(url, commit, &root, gh_account);
        } else {
            Self::ensure_at_commit(commit, &root);
        }

        // Lock released on `lock_file` drop.

        RepoFixture {
            name,
            url,
            commit,
            root,
            gh_account: Some(gh_account),
        }
    }

    /// Performs a blobless clone of `url` into `dest`, then checks out `commit`.
    fn clone_at(url: &str, commit: &str, dest: &Path) {
        let dest_str = dest
            .to_str()
            .unwrap_or_else(|| panic!("non-UTF-8 clone path: {}", dest.display()));

        let status = Command::new("git")
            .args(["clone", "--filter=blob:none", url, dest_str])
            .status()
            .unwrap_or_else(|e| panic!("git is not available on PATH — install git ({e})"));

        assert!(
            status.success(),
            "git clone --filter=blob:none {url} {dest_str} failed (exit {status})"
        );

        let status = Command::new("git")
            .args(["-C", dest_str, "checkout", commit])
            .status()
            .expect("git checkout failed");

        assert!(
            status.success(),
            "git -C {dest_str} checkout {commit} failed (exit {status})"
        );
    }

    /// Switches to `gh_account`, then clones `url` via `gh repo clone` into `dest`
    /// and checks out `commit`.
    fn gh_clone_at(url: &str, commit: &str, dest: &Path, gh_account: &str) {
        let dest_str = dest
            .to_str()
            .unwrap_or_else(|| panic!("non-UTF-8 clone path: {}", dest.display()));

        let status = Command::new("gh")
            .args(["auth", "switch", "--user", gh_account])
            .status()
            .unwrap_or_else(|e| panic!("gh is not available on PATH — install gh ({e})"));

        assert!(
            status.success(),
            "gh auth switch --user {gh_account} failed (exit {status})"
        );

        let status = Command::new("gh")
            .args(["repo", "clone", url, dest_str, "--", "--filter=blob:none"])
            .status()
            .unwrap_or_else(|e| panic!("gh repo clone failed ({e})"));

        assert!(
            status.success(),
            "gh repo clone {url} {dest_str} failed (exit {status})"
        );

        let status = Command::new("git")
            .args(["-C", dest_str, "checkout", commit])
            .status()
            .expect("git checkout failed");

        assert!(
            status.success(),
            "git -C {dest_str} checkout {commit} failed (exit {status})"
        );
    }

    /// Verifies that an existing clone is at `commit`; fetches and checks out if not.
    fn ensure_at_commit(commit: &str, root: &Path) {
        let root_str = root
            .to_str()
            .unwrap_or_else(|| panic!("non-UTF-8 repo path: {}", root.display()));

        let output = Command::new("git")
            .args(["-C", root_str, "rev-parse", "HEAD"])
            .output()
            .unwrap_or_else(|e| panic!("git rev-parse HEAD failed in {root_str}: {e}"));

        let current = String::from_utf8_lossy(&output.stdout).trim().to_string();

        if !current.starts_with(commit) {
            // Attempt to fetch the specific ref before checking out.
            let _ = Command::new("git")
                .args([
                    "-C",
                    root_str,
                    "fetch",
                    "--filter=blob:none",
                    "origin",
                    commit,
                ])
                .status();

            let status = Command::new("git")
                .args(["-C", root_str, "checkout", commit])
                .status()
                .expect("git checkout failed");

            assert!(
                status.success(),
                "git -C {root_str} checkout {commit} failed (exit {status}); \
                 HEAD was {current}"
            );
        }
    }
}

/// Expected values and performance constraints for a single repository's standard suite.
///
/// Passed alongside a [`RepoFixture`] to [`crate::suite::run_standard_suite`] to
/// drive the 5-step verification pattern without duplicating assertion logic.
pub struct RepoSpec {
    /// Minimum number of workspace packages that must be discovered.
    ///
    /// Set to `0` for repos whose package manager is not pnpm, since
    /// `PnpmWorkspaceDiscovery` will return an empty topology for those.
    pub min_packages: usize,

    /// A sampled cross-package import to verify resolution: `(importer_rel, expected_rel)`.
    ///
    /// Both paths are relative to the repository root.  The suite asserts that an
    /// import edge exists from `importer` to `expected`.  Set to `None` to skip
    /// this step.
    pub sampled_resolution: Option<(&'static str, &'static str)>,

    /// Path (relative to repo root) of the file to use as the "changed" seed for
    /// the affected-set pruning check (step 4).
    ///
    /// If the file is not present in the graph the step is skipped with a warning.
    pub changed_file_rel: &'static str,

    /// The affected set for `changed_file_rel` must be ≤ this fraction of total files.
    ///
    /// Use a value close to `1.0` for hub files (e.g. `0.9`); tighter values
    /// (e.g. `0.3`) are more meaningful for leaf files.
    pub max_affected_fraction: f64,

    /// Full graph build (parse + resolve + edge construction) must complete within
    /// this many seconds.
    pub max_build_secs: u64,

    /// Maximum number of parse errors to tolerate before failing step 1.
    ///
    /// The tree-sitter TSX grammar produces spurious `ERROR` nodes for `&`
    /// characters in JSX attribute values and text content.  Set this to the
    /// known baseline error count for a given repo so that the suite tolerates
    /// these grammar limitations without masking real regressions.
    pub max_parse_errors: usize,

    /// Relative path prefixes to exclude from file collection.
    ///
    /// Any `.ts` file whose path (relative to the repo root) starts with one of
    /// these prefixes is excluded before the graph is built.  Use this to skip
    /// auto-generated or vendor subtrees that contain intentionally invalid
    /// TypeScript (e.g. `"crates/"` in turborepo).
    pub exclude_path_prefixes: &'static [&'static str],
}
