//! Dependency-manifest path classification.
//!
//! Recognises paths that describe a project's external dependencies —
//! JS lockfiles, `package.json`, and `Cargo.lock` — so the `affected`
//! pipeline can treat them specially instead of as inert, un-importable
//! source files (see `docs/briefs/f1-lockfile-deopt.md`, F-1).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::diff::diff_lockfiles;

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
    /// `package.json` — dependency-field edits are not diffed precisely.
    PackageJson,
    /// `Cargo.lock` — recognised for deopt, not precisely diffed (yet).
    CargoLock,
}

impl ManifestKind {
    /// Returns `true` for every lockfile variant (JS lockfiles and
    /// `Cargo.lock`), `false` for `PackageJson`.
    ///
    /// Lockfiles are generated, composite-hashable snapshots of the resolved
    /// dependency tree; `package.json` is a hand-edited manifest whose
    /// dependency-field edits this module does not diff precisely (see
    /// [`ManifestKind::is_precise_diff_supported`]).
    pub fn is_lockfile(self) -> bool {
        !matches!(self, ManifestKind::PackageJson)
    }

    /// Returns `true` iff `soll_lockfile::parser::parser_for_path` has an
    /// adapter for this kind, i.e. precise composite-hash diffing is possible.
    ///
    /// This is true for exactly the four JS lockfile formats; `package.json`
    /// and `Cargo.lock` always fall back to the conservative deopt path.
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

/// The result of resolving a set of changed paths for manifest handling:
/// the external packages whose composite hash changed (precise diffs), plus
/// any manifests that could not be diffed precisely (conservative deopts).
#[derive(Debug, Default)]
pub struct ManifestResolution {
    /// Package names to feed into `AffectedSet::compute_with_deps`.
    pub changed_packages: HashSet<String>,
    /// Manifests that fell back to the conservative deopt path.
    pub deopts: Vec<Deopt>,
}

/// Parses a lockfile at `path` from `content` and returns its composite
/// package hashes, or `None` if parsing fails.
fn hash_lockfile(
    path: &Path,
    content: &str,
) -> Option<std::collections::HashMap<String, crate::types::PackageCompositeHash>> {
    let parser = crate::parser::parser_for_path(path)?;
    let lockfile = parser.parse(content).ok()?;
    Some(crate::composite::compute_composite_hashes(&lockfile))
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

        let (Some(old_hashes), Some(new_hashes)) = (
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

        let diff = diff_lockfiles(&old_hashes, &new_hashes);

        // Bug 2 fix: when lockfile content differs but produces no precise diff
        // (e.g., formatting-only change), emit a conservative deopt rather than
        // silently dropping the change. Only skip the deopt when content is
        // byte-identical (genuinely unchanged).
        if diff.is_empty() && base_content != current_content {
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
        let read_current = |_: &Path| Some("{}".to_string());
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
