//! Dependency-manifest path classification.
//!
//! Recognises paths that describe a project's external dependencies —
//! JS lockfiles, `package.json`, and `Cargo.lock` — so the `affected`
//! pipeline can treat them specially instead of as inert, un-importable
//! source files (see `docs/briefs/f1-lockfile-deopt.md`, F-1).

use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::diff::diff_lockfiles;
use crate::importers::{diff_importers, ImporterDiff, ProjectDiff};
use crate::package_json::diff_package_json;

/// The kind of dependency manifest a changed path represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ManifestKind {
    /// `pnpm-lock.yaml`.
    PnpmLock,
    /// `package-lock.json`.
    NpmLock,
    /// `yarn.lock`.
    YarnLock,
    /// `bun.lock`.
    BunLock,
    /// `package.json` — diffed by field. Dependency sections select the
    /// changed dependency names, except a workspace, link, file or portal
    /// spec, which deopts. Every field outside the inert list (`version`,
    /// `description`, `keywords`, `license`, `author`, `contributors`,
    /// `repository`, `homepage`, `bugs`, `funding`, `private`) deopts.
    PackageJson,
    /// `Cargo.lock` — recognised for deopt, not precisely diffed (yet).
    CargoLock,
    /// `BUILD` or `BUILD.bazel` — changes every file of its Bazel package.
    BazelBuild,
    /// `MODULE.bazel`, `WORKSPACE`, `.bazelrc`, `*.bzl` and similar files that
    /// can change any Bazel target.
    BazelWorkspace,
}

impl ManifestKind {
    /// Returns `true` for every lockfile variant (JS lockfiles and
    /// `Cargo.lock`), `false` for `PackageJson`.
    ///
    /// Lockfiles are generated, composite-hashable snapshots of the resolved
    /// dependency tree; `package.json` is a hand-edited manifest that is
    /// diffed by field instead of by composite hash.
    pub fn is_lockfile(self) -> bool {
        matches!(
            self,
            ManifestKind::PnpmLock
                | ManifestKind::NpmLock
                | ManifestKind::YarnLock
                | ManifestKind::BunLock
                | ManifestKind::CargoLock
        )
    }

    /// Returns `true` iff `soll_lockfile::parser::parser_for_path` has an
    /// adapter for this kind, i.e. precise composite-hash diffing is possible.
    ///
    /// This is true for exactly the four JS lockfile formats. `package.json`
    /// has its own field diff, and `Cargo.lock` always falls back to the
    /// conservative deopt path.
    pub fn is_precise_diff_supported(self) -> bool {
        matches!(
            self,
            ManifestKind::PnpmLock
                | ManifestKind::NpmLock
                | ManifestKind::YarnLock
                | ManifestKind::BunLock
        )
    }
}

/// Classifies `path` as a dependency manifest by file name, or `None` if it
/// is not a recognised manifest.
pub fn classify(path: &Path) -> Option<ManifestKind> {
    match path.file_name()?.to_str()? {
        "pnpm-lock.yaml" => Some(ManifestKind::PnpmLock),
        "package-lock.json" => Some(ManifestKind::NpmLock),
        "yarn.lock" => Some(ManifestKind::YarnLock),
        "bun.lock" => Some(ManifestKind::BunLock),
        "package.json" => Some(ManifestKind::PackageJson),
        "Cargo.lock" => Some(ManifestKind::CargoLock),
        "BUILD" | "BUILD.bazel" => Some(ManifestKind::BazelBuild),
        "MODULE.bazel" | "MODULE.bazel.lock" | "WORKSPACE" | "WORKSPACE.bazel" | ".bazelrc"
        | ".bazelversion" => Some(ManifestKind::BazelWorkspace),
        name if name.ends_with(".bzl") => Some(ManifestKind::BazelWorkspace),
        _ => None,
    }
}

/// The scope of files a conservative deopt covers.
///
/// A root-level manifest (e.g. `pnpm-lock.yaml` at the workspace root) can
/// affect any package, so it deopts to the entire workspace. A manifest
/// nested under a package directory (e.g. `packages/foo/package.json`)
/// only deopts that package's own files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeoptScope {
    /// Every file in the graph is covered.
    Workspace,
    /// Only files whose repo-relative path starts with this prefix (the
    /// manifest's parent directory) are covered.
    Package(String),
    /// Files of the Bazel package rooted at this directory: the directory
    /// and its subdirectories, excluding subdirectories that have their own
    /// `BUILD` or `BUILD.bazel`. The empty string is the repository root.
    BazelPackage(String),
}

/// A conservative-deopt record: a manifest change soll could not diff
/// precisely, so it was handled by over-selecting rather than pruning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deopt {
    /// Human-readable reason the manifest could not be diffed precisely.
    pub reason: String,
    /// The repo-relative path of the manifest that triggered the deopt.
    pub path: String,
    /// The set of files this deopt covers (see [`DeoptScope`]).
    pub scope: DeoptScope,
    /// `true` iff the change was still handled precisely (never set here —
    /// a `Deopt` by construction represents an imprecise handling).
    pub precise: bool,
}

/// Derives the [`DeoptScope`] for a manifest at `path`: `Workspace` when the
/// manifest sits at the repo root (no parent directory), otherwise
/// `Package` scoped to the manifest's parent directory.
fn deopt_scope_for(path: &Path) -> DeoptScope {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            DeoptScope::Package(parent.display().to_string())
        }
        _ => DeoptScope::Workspace,
    }
}

/// Returns `true` iff the root-relative directory `dir` under `root` has a
/// `BUILD` or `BUILD.bazel` file, i.e. it is the root of a Bazel package.
pub fn is_bazel_package_dir(root: &Path, dir: &str) -> bool {
    let directory = root.join(dir);
    directory.join("BUILD.bazel").is_file() || directory.join("BUILD").is_file()
}

fn parent_dir(path: &Path) -> String {
    path.parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default()
}

/// Dependency names that changed in one importer of a lockfile.
///
/// An importer is a workspace package. A name is in the set when its group,
/// specifier or resolved version changed, or when it was added or removed.
/// The caller selects the files under `dir` that use the names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImporterChange {
    /// The repo-relative directory of the importer. The empty string is the
    /// repository root.
    pub dir: String,
    /// The changed dependency names.
    pub names: BTreeSet<String>,
}

/// The result of resolving a set of changed paths for manifest handling:
/// the external packages whose composite hash changed (precise diffs), plus
/// any manifests that could not be diffed precisely (conservative deopts).
#[derive(Debug, Default)]
pub struct ManifestResolution {
    /// Package names to feed into `AffectedSet::compute_with_deps`.
    pub changed_packages: HashSet<String>,
    /// Dependency names that changed in one importer, ordered by directory.
    pub importer_changes: Vec<ImporterChange>,
    /// Manifests that fell back to the conservative deopt path.
    pub deopts: Vec<Deopt>,
}

/// The composite package hashes of a lockfile and the hash of its environment
/// part, if the format has one.
struct LockfileHashes {
    packages: std::collections::HashMap<String, crate::types::PackageCompositeHash>,
    environment: Option<crate::types::PackageCompositeHash>,
}

/// Parses a lockfile at `path` from `content` and returns its hashes, or
/// `None` if parsing fails.
fn hash_lockfile(path: &Path, content: &str) -> Option<LockfileHashes> {
    let parser = crate::parser::parser_for_path(path)?;
    let (lockfile, environment) = parser.parse_with_environment(content).ok()?;
    Some(LockfileHashes {
        packages: crate::composite::compute_composite_hashes(&lockfile),
        environment,
    })
}

fn importer_dir(lockfile: &Path, importer: &str) -> Option<String> {
    let joined = lockfile.parent().unwrap_or(Path::new("")).join(importer);
    let mut dir = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => dir.push(part),
            _ => return None,
        }
    }
    Some(dir.display().to_string())
}

fn has_workspace_package(
    dir: &str,
    read_base: &dyn Fn(&Path) -> Option<String>,
    read_current: &dyn Fn(&Path) -> Option<String>,
) -> bool {
    let manifest = Path::new(dir).join("package.json");
    read_current(&manifest).is_some() || read_base(&manifest).is_some()
}

fn importer_scope(dir: &str) -> DeoptScope {
    if dir.is_empty() {
        DeoptScope::Workspace
    } else {
        DeoptScope::Package(dir.to_string())
    }
}

fn resolve_importers(
    lockfile: &Path,
    diffs: Vec<ImporterDiff>,
    read_base: &dyn Fn(&Path) -> Option<String>,
    read_current: &dyn Fn(&Path) -> Option<String>,
    resolution: &mut ManifestResolution,
) {
    for diff in diffs {
        let Some(dir) = importer_dir(lockfile, &diff.dir) else {
            resolution.deopts.push(manifest_deopt(
                lockfile,
                format!(
                    "pnpm importer {} is outside the lockfile directory",
                    diff.dir
                ),
            ));
            continue;
        };
        if !has_workspace_package(&dir, read_base, read_current) {
            resolution.deopts.push(Deopt {
                scope: importer_scope(&dir),
                ..manifest_deopt(
                    lockfile,
                    format!("pnpm importer {dir} is not a workspace package"),
                )
            });
            continue;
        }
        if !diff.unattributed.is_empty() {
            resolution.deopts.push(Deopt {
                scope: importer_scope(&dir),
                ..manifest_deopt(
                    lockfile,
                    format!(
                        "pnpm importer {dir} changed {}",
                        diff.unattributed.join(", ")
                    ),
                )
            });
        }
        if !diff.names.is_empty() {
            resolution.importer_changes.push(ImporterChange {
                dir,
                names: diff.names,
            });
        }
    }
}

fn manifest_deopt(path: &Path, reason: String) -> Deopt {
    Deopt {
        reason,
        path: path.display().to_string(),
        scope: deopt_scope_for(path),
        precise: false,
    }
}

fn resolve_package_json(
    path: &Path,
    read_base: &dyn Fn(&Path) -> Option<String>,
    read_current: &dyn Fn(&Path) -> Option<String>,
    resolution: &mut ManifestResolution,
) {
    let (Some(base), Some(current)) = (read_base(path), read_current(path)) else {
        resolution.deopts.push(manifest_deopt(
            path,
            "precise diffing not supported for this manifest kind".to_string(),
        ));
        return;
    };
    let Some(change) = diff_package_json(&base, &current) else {
        resolution.deopts.push(manifest_deopt(
            path,
            "failed to parse package.json".to_string(),
        ));
        return;
    };
    resolution.changed_packages.extend(change.dependencies);
    for name in change.workspace_links {
        resolution.deopts.push(manifest_deopt(
            path,
            format!("package.json dependency {name} is a workspace link"),
        ));
    }
    for field in change.changed_fields {
        resolution.deopts.push(manifest_deopt(
            path,
            format!("package.json field {field} changed"),
        ));
    }
}

/// Resolves manifest handling for every changed path: for each path that
/// classifies as a precisely-diffable lockfile, reads its base and current
/// content via the injected closures and diffs their composite hashes into
/// `changed_packages`. Any manifest that cannot be diffed precisely (no
/// base pre-image, unsupported format, or parse failure) is recorded as a
/// [`Deopt`] instead of being silently dropped — this is what prevents F-1's
/// silent-prune failure mode.
///
/// Non-manifest paths are ignored entirely (they are handled by the normal
/// source-file affected-set BFS).
pub fn resolve_manifest_changes(
    changed: &[PathBuf],
    read_base: &dyn Fn(&Path) -> Option<String>,
    read_current: &dyn Fn(&Path) -> Option<String>,
) -> ManifestResolution {
    let mut resolution = ManifestResolution::default();

    for path in changed {
        let Some(kind) = classify(path) else {
            continue;
        };
        match kind {
            ManifestKind::BazelBuild => {
                resolution.deopts.push(Deopt {
                    reason: "bazel BUILD file changed".to_string(),
                    path: path.display().to_string(),
                    scope: DeoptScope::BazelPackage(parent_dir(path)),
                    precise: false,
                });
                continue;
            }
            ManifestKind::BazelWorkspace => {
                resolution.deopts.push(Deopt {
                    reason: "bazel workspace configuration changed".to_string(),
                    path: path.display().to_string(),
                    scope: DeoptScope::Workspace,
                    precise: false,
                });
                continue;
            }
            ManifestKind::PackageJson => {
                resolve_package_json(path, read_base, read_current, &mut resolution);
                continue;
            }
            _ => {}
        }
        if !kind.is_precise_diff_supported() {
            resolution.deopts.push(Deopt {
                reason: "precise diffing not supported for this manifest kind".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                precise: false,
            });
            continue;
        }

        let (Some(base_content), Some(current_content)) = (read_base(path), read_current(path))
        else {
            resolution.deopts.push(Deopt {
                reason: "no base pre-image available".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                precise: false,
            });
            continue;
        };

        let (Some(old), Some(new)) = (
            hash_lockfile(path, &base_content),
            hash_lockfile(path, &current_content),
        ) else {
            resolution.deopts.push(Deopt {
                reason: "failed to parse lockfile".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                precise: false,
            });
            continue;
        };

        let environment_changed = old.environment != new.environment;
        if environment_changed {
            resolution.deopts.push(Deopt {
                reason: "pnpm package manager or config dependencies changed".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                precise: false,
            });
        }

        let diff = diff_lockfiles(&old.packages, &new.packages);
        let project_diff = match kind {
            ManifestKind::PnpmLock => {
                diff_importers(&base_content, &current_content).unwrap_or_default()
            }
            _ => ProjectDiff::default(),
        };
        let only_importers_changed =
            !project_diff.importers.is_empty() && !project_diff.other_changed;
        resolve_importers(
            path,
            project_diff.importers,
            read_base,
            read_current,
            &mut resolution,
        );

        // Bug 2 fix: when lockfile content differs but produces no precise diff
        // (e.g., formatting-only change), emit a conservative deopt rather than
        // silently dropping the change. Only skip the deopt when content is
        // byte-identical (genuinely unchanged).
        if diff.is_empty()
            && base_content != current_content
            && !environment_changed
            && !only_importers_changed
        {
            resolution.deopts.push(Deopt {
                reason: "lockfile changed but no package-level diff detected".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                precise: false,
            });
        } else {
            resolution.changed_packages.extend(diff);
        }
    }

    resolution
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn classify_recognises_pnpm_lock() {
        assert_eq!(
            classify(Path::new("pnpm-lock.yaml")),
            Some(ManifestKind::PnpmLock)
        );
    }

    #[test]
    fn classify_recognises_npm_lock() {
        assert_eq!(
            classify(Path::new("package-lock.json")),
            Some(ManifestKind::NpmLock)
        );
    }

    #[test]
    fn classify_recognises_yarn_lock() {
        assert_eq!(
            classify(Path::new("yarn.lock")),
            Some(ManifestKind::YarnLock)
        );
    }

    #[test]
    fn classify_recognises_bun_lock() {
        assert_eq!(classify(Path::new("bun.lock")), Some(ManifestKind::BunLock));
    }

    #[test]
    fn classify_recognises_package_json() {
        assert_eq!(
            classify(Path::new("package.json")),
            Some(ManifestKind::PackageJson)
        );
    }

    #[test]
    fn classify_recognises_cargo_lock() {
        assert_eq!(
            classify(Path::new("Cargo.lock")),
            Some(ManifestKind::CargoLock)
        );
    }

    #[test]
    fn classify_recognises_nested_lockfile_path() {
        assert_eq!(
            classify(Path::new("packages/x/pnpm-lock.yaml")),
            Some(ManifestKind::PnpmLock)
        );
    }

    #[test]
    fn classify_returns_none_for_non_manifest_path() {
        assert_eq!(classify(Path::new("src/a.ts")), None);
    }

    #[test]
    fn classify_recognises_bazel_build_files() {
        assert_eq!(
            classify(Path::new("pkg/BUILD")),
            Some(ManifestKind::BazelBuild)
        );
        assert_eq!(
            classify(Path::new("pkg/BUILD.bazel")),
            Some(ManifestKind::BazelBuild)
        );
    }

    #[test]
    fn classify_recognises_bazel_workspace_files() {
        for name in [
            "MODULE.bazel",
            "MODULE.bazel.lock",
            "WORKSPACE",
            "WORKSPACE.bazel",
            ".bazelrc",
            ".bazelversion",
            "tools/defs.bzl",
        ] {
            assert_eq!(
                classify(Path::new(name)),
                Some(ManifestKind::BazelWorkspace),
                "{name}"
            );
        }
    }

    #[test]
    fn classify_ignores_files_that_only_resemble_bazel_files() {
        assert_eq!(classify(Path::new("BUILD.md")), None);
        assert_eq!(classify(Path::new("defs.bzl.ts")), None);
    }

    #[test]
    fn bazel_files_are_not_lockfiles() {
        assert!(!ManifestKind::BazelBuild.is_lockfile());
        assert!(!ManifestKind::BazelWorkspace.is_lockfile());
    }

    #[test]
    fn resolve_manifest_changes_build_file_deopts_to_its_bazel_package() {
        let changed = vec![PathBuf::from("pkg/foo/BUILD.bazel")];
        let resolution = resolve_manifest_changes(&changed, &|_| None, &|_| None);
        assert_eq!(resolution.deopts.len(), 1);
        assert_eq!(
            resolution.deopts[0].scope,
            DeoptScope::BazelPackage("pkg/foo".to_string())
        );
    }

    #[test]
    fn resolve_manifest_changes_root_build_file_deopts_to_the_root_package() {
        let changed = vec![PathBuf::from("BUILD")];
        let resolution = resolve_manifest_changes(&changed, &|_| None, &|_| None);
        assert_eq!(
            resolution.deopts[0].scope,
            DeoptScope::BazelPackage(String::new())
        );
    }

    #[test]
    fn resolve_manifest_changes_nested_bzl_file_deopts_to_workspace_with_reason() {
        let changed = vec![PathBuf::from("pkg/foo/rules.bzl")];
        let resolution = resolve_manifest_changes(&changed, &|_| None, &|_| None);
        assert_eq!(resolution.deopts.len(), 1);
        assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
        assert!(!resolution.deopts[0].reason.is_empty());
    }

    #[test]
    fn is_bazel_package_dir_detects_build_files() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::create_dir_all(dir.path().join("c")).unwrap();
        std::fs::write(dir.path().join("a/BUILD"), "").unwrap();
        std::fs::write(dir.path().join("c/BUILD.bazel"), "").unwrap();
        assert!(is_bazel_package_dir(dir.path(), "a"));
        assert!(is_bazel_package_dir(dir.path(), "c"));
        assert!(!is_bazel_package_dir(dir.path(), "a/b"));
    }

    #[test]
    fn is_lockfile_false_for_package_json() {
        assert!(!ManifestKind::PackageJson.is_lockfile());
    }

    #[test]
    fn is_lockfile_true_for_cargo_lock() {
        assert!(ManifestKind::CargoLock.is_lockfile());
    }

    #[test]
    fn is_lockfile_true_for_all_js_lock_variants() {
        assert!(ManifestKind::PnpmLock.is_lockfile());
        assert!(ManifestKind::NpmLock.is_lockfile());
        assert!(ManifestKind::YarnLock.is_lockfile());
        assert!(ManifestKind::BunLock.is_lockfile());
    }

    #[test]
    fn is_precise_diff_supported_false_for_cargo_lock() {
        assert!(!ManifestKind::CargoLock.is_precise_diff_supported());
    }

    #[test]
    fn is_precise_diff_supported_false_for_package_json() {
        assert!(!ManifestKind::PackageJson.is_precise_diff_supported());
    }

    #[test]
    fn is_precise_diff_supported_true_for_js_lockfiles() {
        assert!(ManifestKind::PnpmLock.is_precise_diff_supported());
        assert!(ManifestKind::NpmLock.is_precise_diff_supported());
        assert!(ManifestKind::YarnLock.is_precise_diff_supported());
        assert!(ManifestKind::BunLock.is_precise_diff_supported());
    }

    #[test]
    fn resolve_manifest_changes_reports_bumped_package_precisely() {
        let changed = vec![std::path::PathBuf::from("pnpm-lock.yaml")];
        let old_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.20:\n    resolution: {integrity: sha512-old==}\n";
        let new_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-new==}\n";
        let read_base = |_: &Path| Some(old_content.to_string());
        let read_current = |_: &Path| Some(new_content.to_string());
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);
        assert!(resolution.changed_packages.contains("lodash"));
        assert!(resolution.deopts.is_empty());
    }

    #[test]
    fn resolve_manifest_changes_identical_content_yields_empty() {
        let changed = vec![std::path::PathBuf::from("pnpm-lock.yaml")];
        let content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-same==}\n";
        let read_base = |_: &Path| Some(content.to_string());
        let read_current = |_: &Path| Some(content.to_string());
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);
        assert!(resolution.changed_packages.is_empty());
        assert!(resolution.deopts.is_empty());
    }

    #[test]
    fn resolve_manifest_changes_missing_base_deopts_without_panicking() {
        let changed = vec![std::path::PathBuf::from("pnpm-lock.yaml")];
        let read_base = |_: &Path| None;
        let read_current = |_: &Path| {
            Some("lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21: {}\n".to_string())
        };
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);
        assert!(resolution.changed_packages.is_empty());
        assert_eq!(resolution.deopts.len(), 1);
        assert_eq!(resolution.deopts[0].path, "pnpm-lock.yaml");
        assert!(!resolution.deopts[0].precise);
    }

    #[test]
    fn resolve_manifest_changes_package_json_deopts_to_package_scope() {
        let changed = vec![std::path::PathBuf::from("packages/foo/package.json")];
        let read_base = |_: &Path| Some("{}".to_string());
        let read_current = |_: &Path| Some("{\"main\":\"index.js\"}".to_string());
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);
        assert_eq!(resolution.deopts.len(), 1);
        assert_eq!(
            resolution.deopts[0].scope,
            DeoptScope::Package("packages/foo".to_string())
        );
    }

    #[test]
    fn resolve_manifest_changes_root_manifest_deopts_to_workspace_scope() {
        let changed = vec![std::path::PathBuf::from("pnpm-lock.yaml")];
        let read_base = |_: &Path| None;
        let read_current = |_: &Path| Some("lockfileVersion: '9.0'\npackages: {}\n".to_string());
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);
        assert_eq!(resolution.deopts.len(), 1);
        assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
    }

    #[test]
    fn resolve_manifest_changes_byte_differs_but_empty_diff_deopts() {
        // Bug 2 test: lockfile content changed but composite hash diff is empty
        // (e.g., formatting-only change). Must emit a deopt, not silently drop.
        let changed = vec![std::path::PathBuf::from("pnpm-lock.yaml")];
        let base_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-same==}\n";
        let current_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21: {resolution: {integrity: sha512-same==}}\n"; // Same package, different formatting
        let read_base = |_: &Path| Some(base_content.to_string());
        let read_current = |_: &Path| Some(current_content.to_string());
        let resolution = resolve_manifest_changes(&changed, &read_base, &read_current);

        // Should produce neither precise packages (diff is empty) nor be silent:
        // must emit a deopt for the manifest change that couldn't be attributed.
        assert!(
            resolution.changed_packages.is_empty(),
            "expected no precise packages for formatting-only change"
        );
        assert_eq!(
            resolution.deopts.len(),
            1,
            "expected exactly one deopt for byte-diff with empty precise diff"
        );
        assert_eq!(resolution.deopts[0].path, "pnpm-lock.yaml");
        assert!(!resolution.deopts[0].precise);
    }
}
