//! Dependency-manifest path classification.
//!
//! Recognises paths that describe a project's external dependencies —
//! JS lockfiles, `package.json`, and `Cargo.lock` — so the `affected`
//! pipeline can treat them specially instead of as inert, un-importable
//! source files (see `docs/briefs/f1-lockfile-deopt.md`, F-1).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};
use soll_core::path::{normalize_path, RootRelativePath};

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
    CargoToml,
    BuildScript,
    RustBuildConfig,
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
    /// dependency tree; `package.json` is a hand-edited manifest whose
    /// dependency-field edits this module does not diff precisely (see
    /// [`ManifestKind::is_precise_diff_supported`]).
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

    pub fn is_cargo_input(self) -> bool {
        matches!(
            self,
            ManifestKind::CargoLock
                | ManifestKind::CargoToml
                | ManifestKind::BuildScript
                | ManifestKind::RustBuildConfig
        )
    }

    /// Returns `true` for `BazelBuild` and `BazelWorkspace`.
    pub fn is_bazel(self) -> bool {
        matches!(
            self,
            ManifestKind::BazelBuild | ManifestKind::BazelWorkspace
        )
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
    let name = path.file_name()?.to_str()?;
    if is_cargo_config_name(name) && parent_name(path) == Some(".cargo") {
        return Some(ManifestKind::RustBuildConfig);
    }
    match name {
        "rust-toolchain.toml" | "rust-toolchain" => Some(ManifestKind::RustBuildConfig),
        "Cargo.toml" => Some(ManifestKind::CargoToml),
        "build.rs" => Some(ManifestKind::BuildScript),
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

fn is_cargo_config_name(name: &str) -> bool {
    name == "config" || name.ends_with(".toml")
}

/// Files that the Cargo configs of the root include, resolved from the root.
pub fn cargo_config_includes(read: &dyn Fn(&Path) -> Option<String>) -> HashSet<PathBuf> {
    let mut included = HashSet::new();
    let mut pending: Vec<PathBuf> = [".cargo/config.toml", ".cargo/config"]
        .map(PathBuf::from)
        .into();
    while let Some(config) = pending.pop() {
        let Some(table) = read(&config).and_then(|text| text.parse::<toml::Table>().ok()) else {
            continue;
        };
        let entries = match table.get("include") {
            Some(toml::Value::Array(entries)) => entries.iter().collect(),
            Some(entry) => vec![entry],
            None => Vec::new(),
        };
        for entry in entries {
            let Some(target) = entry.as_str().or_else(|| entry.get("path")?.as_str()) else {
                continue;
            };
            let parent = config.parent().unwrap_or(Path::new(""));
            let target = normalize_path(&parent.join(target));
            if included.insert(target.clone()) {
                pending.push(target);
            }
        }
    }
    included
}

fn parent_name(path: &Path) -> Option<&str> {
    path.parent()?.file_name()?.to_str()
}

/// Returns `true` iff `path` names a Bazel file: a `BUILD` or `BUILD.bazel`
/// file, a workspace configuration file or a `*.bzl` file.
pub fn is_bazel_file(path: &Path) -> bool {
    classify(path).is_some_and(ManifestKind::is_bazel)
}

/// The kind of a changed Bazel file as `bazelChanges` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BazelChangeKind {
    /// `BUILD` or `BUILD.bazel`.
    Build,
    /// `MODULE.bazel`, `MODULE.bazel.lock`, `WORKSPACE`, `WORKSPACE.bazel`,
    /// `.bazelrc` or `.bazelversion`.
    Workspace,
    /// A `*.bzl` file.
    Macro,
}

impl BazelChangeKind {
    /// The kind name in the JSON output: `build`, `workspace` or `macro`.
    pub fn as_str(self) -> &'static str {
        match self {
            BazelChangeKind::Build => "build",
            BazelChangeKind::Workspace => "workspace",
            BazelChangeKind::Macro => "macro",
        }
    }
}

impl Serialize for BazelChangeKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// A changed Bazel file, listed apart from the affected selection.
///
/// Serializes as `{ "path", "kind", "package" }`, the shape of `bazelChanges`
/// in the CLI and JNI output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BazelChange {
    /// The repo-relative path of the changed file.
    pub path: String,
    /// The kind of the file.
    pub kind: BazelChangeKind,
    /// The Bazel package directory relative to the repository root, without
    /// a leading `//` and without a trailing `/`. The empty string is the
    /// repository root.
    pub package: String,
}

/// Lists the Bazel files among the repo-relative `changed` paths, sorted by
/// path and unique.
///
/// The package of a `BUILD` file is its directory. The package of a `*.bzl`
/// file is the directory of the nearest `BUILD` or `BUILD.bazel` at or above
/// it, found with `is_package_dir`, and the root when there is none. The
/// package of a workspace file is the root.
pub fn bazel_changes(
    changed: &[PathBuf],
    is_package_dir: &dyn Fn(&str) -> bool,
) -> Vec<BazelChange> {
    let mut by_path = std::collections::BTreeMap::new();
    for path in changed {
        let kind = match classify(path) {
            Some(ManifestKind::BazelBuild) => BazelChangeKind::Build,
            Some(ManifestKind::BazelWorkspace) if is_bzl(path) => BazelChangeKind::Macro,
            Some(ManifestKind::BazelWorkspace) => BazelChangeKind::Workspace,
            _ => continue,
        };
        let package = match kind {
            BazelChangeKind::Build => parent_dir(path),
            BazelChangeKind::Workspace => String::new(),
            BazelChangeKind::Macro => nearest_package_dir(&parent_dir(path), is_package_dir),
        };
        let path = path.display().to_string();
        by_path.insert(
            path.clone(),
            BazelChange {
                path,
                kind,
                package,
            },
        );
    }
    by_path.into_values().collect()
}

/// Lists the Bazel files among `changed` under the repository `root`, like
/// [`bazel_changes`].
///
/// Each path is root-relative or absolute. An absolute path under `root` is
/// made root-relative. A path outside `root` stays as given. Package
/// directories are the directories under `root` with a `BUILD` or
/// `BUILD.bazel` file.
pub fn bazel_changes_in(root: &Path, changed: &[PathBuf]) -> Vec<BazelChange> {
    let root_relative: Vec<PathBuf> = changed
        .iter()
        .map(|path| {
            if path.is_absolute() {
                RootRelativePath::from_absolute(path, root)
                    .map(|relative| PathBuf::from(relative.as_str()))
                    .unwrap_or_else(|| path.clone())
            } else {
                path.clone()
            }
        })
        .collect();
    bazel_changes(&root_relative, &|dir| is_bazel_package_dir(root, dir))
}

fn is_bzl(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "bzl")
}

fn nearest_package_dir(start: &str, is_package_dir: &dyn Fn(&str) -> bool) -> String {
    let mut dir = start;
    loop {
        if dir.is_empty() || is_package_dir(dir) {
            return dir.to_string();
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// The links of a Cargo package to the other packages of the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoPackageLinks {
    /// Folders of the path dependencies of the package, direct and indirect. Edges into them are
    /// crate uses.
    pub dependencies: Vec<String>,
    /// Target root files of those dependencies that lie outside their folders.
    pub roots: Vec<String>,
    /// Set when a target root of a dependency crosses a symbolic link or leaves the repository.
    pub unsafe_root: Option<&'static str>,
    /// Folders of every Cargo package of the workspace. The files of a folder
    /// outside the package belong to the nearest of these folders.
    pub packages: std::sync::Arc<Vec<String>>,
}

type LinksLoader = Box<dyn Fn() -> CargoPackageLinks + Send + Sync>;

struct LazyLinksInner {
    cell: std::sync::OnceLock<CargoPackageLinks>,
    load: LinksLoader,
}

/// Package links that are computed when the first file outside the folder needs them.
#[derive(Clone)]
pub struct LazyCargoLinks(std::sync::Arc<LazyLinksInner>);

impl LazyCargoLinks {
    pub fn new(load: impl Fn() -> CargoPackageLinks + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(LazyLinksInner {
            cell: std::sync::OnceLock::new(),
            load: Box::new(load),
        }))
    }

    pub fn get(&self) -> &CargoPackageLinks {
        self.0.cell.get_or_init(|| (self.0.load)())
    }
}

impl std::fmt::Debug for LazyCargoLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LazyCargoLinks")
    }
}

impl PartialEq for LazyCargoLinks {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LazyCargoLinks {}

type LinkReader = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Tells whether a path crosses a symbolic link.
#[derive(Clone)]
pub struct LinkCheck(std::sync::Arc<LinkReader>);

impl LinkCheck {
    pub fn new(check: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(Box::new(check)))
    }

    /// Whether the root-relative `path`, or a folder above it, is a symbolic link.
    pub fn crosses(&self, path: &str) -> bool {
        (self.0)(path)
    }
}

impl std::fmt::Debug for LinkCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LinkCheck")
    }
}

impl PartialEq for LinkCheck {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LinkCheck {}

/// The data of [`DeoptScope::CargoPackage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoPackageScope {
    /// The package folder, relative to the repository root.
    pub prefix: String,
    /// Target root files that lie outside the folder, relative to the repository root.
    pub roots: Vec<String>,
    /// False when the manifest text names no `path` and no workspace key. Then the links of the
    /// package do not need the manifests of the workspace for the root check.
    pub may_have_path_dependencies: bool,
    pub links: LazyCargoLinks,
    /// A path that crosses a symbolic link is outside the proven forms of the selection.
    pub link_check: LinkCheck,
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
    /// Files that are not below any of these directory prefixes: the files of
    /// the package at the repository root, which are not in another package.
    RootPackage(Vec<String>),
    /// A Cargo package: the files of its folder, its target root files outside
    /// the folder, and the files outside the folder that these reach by module
    /// and include edges.
    CargoPackage(CargoPackageScope),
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
    /// The kind of the manifest that triggered the deopt.
    pub kind: ManifestKind,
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

const MEMBER_LOCAL_TABLES: [&str; 7] =
    ["package", "lib", "bin", "test", "bench", "example", "lints"];

fn cargo_toml_deopt(
    path: &Path,
    base: Option<String>,
    current: Option<String>,
) -> Option<(&'static str, DeoptScope)> {
    let (Some(base), Some(current)) = (base, current) else {
        return Some(("no base pre-image available", DeoptScope::Workspace));
    };
    let (Ok(base), Ok(current)) = (base.parse::<toml::Table>(), current.parse::<toml::Table>())
    else {
        return Some(("cargo manifest could not be parsed", DeoptScope::Workspace));
    };
    if base == current {
        return None;
    }
    let is_root = path
        .parent()
        .is_none_or(|parent| parent.as_os_str().is_empty());
    let only_member_local_tables = base
        .keys()
        .chain(current.keys())
        .filter(|key| base.get(*key) != current.get(*key))
        .all(|key| MEMBER_LOCAL_TABLES.contains(&key.as_str()));
    let scope = if is_root || !only_member_local_tables {
        DeoptScope::Workspace
    } else {
        deopt_scope_for(path)
    };
    Some(("cargo manifest changed", scope))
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

fn hash_lockfile_by_name(
    path: &Path,
    content: &str,
) -> Option<std::collections::HashMap<String, crate::types::PackageCompositeHash>> {
    let parser = crate::parser::parser_for_path(path)?;
    let lockfile = parser.parse_by_name(content).ok()?;
    Some(crate::composite::compute_composite_hashes_by_name(
        &lockfile,
    ))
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
    let included = cargo_config_includes(read_current);

    for path in changed {
        let Some(kind) = classify(path).or_else(|| {
            included
                .contains(path)
                .then_some(ManifestKind::RustBuildConfig)
        }) else {
            continue;
        };
        match kind {
            ManifestKind::BazelBuild => {
                resolution.deopts.push(Deopt {
                    reason: "bazel BUILD file changed".to_string(),
                    path: path.display().to_string(),
                    scope: DeoptScope::BazelPackage(parent_dir(path)),
                    kind,
                    precise: false,
                });
                continue;
            }
            ManifestKind::BazelWorkspace => {
                resolution.deopts.push(Deopt {
                    reason: "bazel workspace configuration changed".to_string(),
                    path: path.display().to_string(),
                    scope: DeoptScope::Workspace,
                    kind,
                    precise: false,
                });
                continue;
            }
            _ => {}
        }
        if kind == ManifestKind::RustBuildConfig {
            resolution.deopts.push(Deopt {
                reason: "rust build configuration changed".to_string(),
                path: path.display().to_string(),
                scope: DeoptScope::Workspace,
                kind,
                precise: false,
            });
            continue;
        }
        if kind == ManifestKind::CargoToml {
            if let Some((reason, scope)) =
                cargo_toml_deopt(path, read_base(path), read_current(path))
            {
                resolution.deopts.push(Deopt {
                    reason: reason.to_string(),
                    path: path.display().to_string(),
                    scope,
                    kind,
                    precise: false,
                });
            }
            continue;
        }
        if !kind.is_precise_diff_supported() {
            resolution.deopts.push(Deopt {
                reason: "precise diffing not supported for this manifest kind".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                kind,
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
                kind,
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
                kind,
                precise: false,
            });
            continue;
        };

        let by_name_diff = match (
            hash_lockfile_by_name(path, &base_content),
            hash_lockfile_by_name(path, &current_content),
        ) {
            (Some(old_by_name), Some(new_by_name)) => diff_lockfiles(&old_by_name, &new_by_name),
            _ => HashSet::new(),
        };

        // Bug 2 fix: when lockfile content differs but produces no precise diff
        // (e.g., formatting-only change), emit a conservative deopt rather than
        // silently dropping the change. Only skip the deopt when content is
        // byte-identical (genuinely unchanged).
        if by_name_diff.is_empty() && base_content != current_content {
            resolution.deopts.push(Deopt {
                reason: "lockfile changed but no package-level diff detected".to_string(),
                path: path.display().to_string(),
                scope: deopt_scope_for(path),
                kind,
                precise: false,
            });
        } else {
            let mut diff = diff_lockfiles(&old_hashes, &new_hashes);
            diff.extend(by_name_diff);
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
    fn bazel_changes_serialize_with_camel_case_fields_and_a_kind_name() {
        let json =
            serde_json::to_value(change("pkg/defs.bzl", BazelChangeKind::Macro, "pkg")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "path": "pkg/defs.bzl", "kind": "macro", "package": "pkg" })
        );
    }

    #[test]
    fn bazel_changes_in_accepts_root_relative_and_absolute_paths() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/BUILD"), "").unwrap();
        let changed = vec![
            dir.path().join("a/b/defs.bzl"),
            PathBuf::from("a/BUILD"),
            PathBuf::from("a/main.ts"),
        ];
        assert_eq!(
            bazel_changes_in(dir.path(), &changed),
            vec![
                change("a/BUILD", BazelChangeKind::Build, "a"),
                change("a/b/defs.bzl", BazelChangeKind::Macro, "a"),
            ]
        );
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

    fn cargo_toml_scopes(path: &str, base: &str, current: &str) -> Vec<DeoptScope> {
        let changed = vec![std::path::PathBuf::from(path)];
        let read_base = |_: &Path| Some(base.to_string());
        let read_current = |_: &Path| Some(current.to_string());
        resolve_manifest_changes(&changed, &read_base, &read_current)
            .deopts
            .into_iter()
            .map(|deopt| deopt.scope)
            .collect()
    }

    #[test]
    fn classify_recognises_cargo_manifests_and_build_configuration() {
        assert_eq!(
            classify(Path::new("crates/a/Cargo.toml")),
            Some(ManifestKind::CargoToml)
        );
        for path in [
            "rust-toolchain.toml",
            "rust-toolchain",
            ".cargo/config.toml",
            "crates/a/.cargo/config",
        ] {
            assert_eq!(
                classify(Path::new(path)),
                Some(ManifestKind::RustBuildConfig),
                "{path}"
            );
        }
        assert_eq!(
            classify(Path::new("crates/a/build.rs")),
            Some(ManifestKind::BuildScript)
        );
        assert_eq!(classify(Path::new("config.toml")), None);
        assert_eq!(classify(Path::new("tools/config.toml")), None);
    }

    #[test]
    fn a_value_change_in_the_root_manifest_deopts_to_workspace_scope() {
        let base = "[workspace.package]\nversion = \"0.1.0\"\n";
        let current = "[workspace.package]\nversion = \"0.2.0\"\n";
        assert_eq!(
            cargo_toml_scopes("Cargo.toml", base, current),
            vec![DeoptScope::Workspace]
        );
    }

    #[test]
    fn a_comment_or_a_key_order_change_of_a_manifest_has_no_deopt() {
        let base = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n";
        let current = "# note\n[package]\nversion = \"0.1.0\"\nname = \"a\"\n";
        assert!(cargo_toml_scopes("Cargo.toml", base, current).is_empty());
        assert!(cargo_toml_scopes("crates/a/Cargo.toml", base, current).is_empty());
    }

    #[test]
    fn a_change_in_the_package_table_of_a_member_deopts_to_the_package_scope() {
        let base = "[package]\nname = \"a\"\nedition = \"2021\"\n";
        let current = "[package]\nname = \"a\"\nedition = \"2024\"\n";
        assert_eq!(
            cargo_toml_scopes("crates/a/Cargo.toml", base, current),
            vec![DeoptScope::Package("crates/a".to_string())]
        );
    }

    #[test]
    fn a_change_in_a_dependency_or_feature_table_of_a_member_deopts_to_workspace_scope() {
        let package = "[package]\nname = \"a\"\n";
        for (base, current) in [
            ("[dependencies]\nx = \"1\"\n", "[dependencies]\nx = \"2\"\n"),
            ("[dev-dependencies]\n", "[dev-dependencies]\nx = \"1\"\n"),
            ("[features]\na = []\n", "[features]\na = [\"b\"]\n"),
            (
                "[target.'cfg(unix)'.dependencies]\n",
                "[target.'cfg(unix)'.dependencies]\nx = \"1\"\n",
            ),
            ("[profile.dev]\n", "[profile.dev]\nopt-level = 1\n"),
        ] {
            assert_eq!(
                cargo_toml_scopes(
                    "crates/a/Cargo.toml",
                    &format!("{package}{base}"),
                    &format!("{package}{current}")
                ),
                vec![DeoptScope::Workspace],
                "{base}"
            );
        }
    }

    #[test]
    fn a_manifest_without_a_base_or_that_does_not_parse_deopts_to_workspace_scope() {
        let changed = vec![std::path::PathBuf::from("crates/a/Cargo.toml")];
        let none = |_: &Path| None;
        let valid = |_: &Path| Some("[package]\nname = \"a\"\n".to_string());
        let broken = |_: &Path| Some("[package\n".to_string());
        for resolution in [
            resolve_manifest_changes(&changed, &none, &valid),
            resolve_manifest_changes(&changed, &valid, &none),
            resolve_manifest_changes(&changed, &valid, &broken),
            resolve_manifest_changes(&changed, &broken, &valid),
        ] {
            assert_eq!(resolution.deopts.len(), 1);
            assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
        }
    }

    #[test]
    fn a_change_of_a_build_script_deopts_to_its_package_or_to_the_workspace() {
        let none = |_: &Path| None;
        for (path, scope) in [
            (
                "crates/a/build.rs",
                DeoptScope::Package("crates/a".to_string()),
            ),
            ("build.rs", DeoptScope::Workspace),
        ] {
            let changed = vec![std::path::PathBuf::from(path)];
            let resolution = resolve_manifest_changes(&changed, &none, &none);
            assert_eq!(resolution.deopts.len(), 1, "{path}");
            assert_eq!(resolution.deopts[0].scope, scope, "{path}");
        }
    }

    #[test]
    fn a_change_of_the_build_configuration_deopts_to_workspace_scope() {
        for path in ["rust-toolchain.toml", "crates/a/.cargo/config.toml"] {
            let changed = vec![std::path::PathBuf::from(path)];
            let none = |_: &Path| None;
            let resolution = resolve_manifest_changes(&changed, &none, &none);
            assert_eq!(resolution.deopts.len(), 1, "{path}");
            assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
        }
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

    fn change(path: &str, kind: BazelChangeKind, package: &str) -> BazelChange {
        BazelChange {
            path: path.to_string(),
            kind,
            package: package.to_string(),
        }
    }

    #[test]
    fn bazel_changes_classifies_each_file_kind() {
        let changed: Vec<PathBuf> = [
            "pkg/BUILD.bazel",
            "BUILD",
            "MODULE.bazel.lock",
            "sub/.bazelrc",
            "pkg/defs.bzl",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        let found = bazel_changes(&changed, &|dir| dir == "pkg");
        assert_eq!(
            found,
            vec![
                change("BUILD", BazelChangeKind::Build, ""),
                change("MODULE.bazel.lock", BazelChangeKind::Workspace, ""),
                change("pkg/BUILD.bazel", BazelChangeKind::Build, "pkg"),
                change("pkg/defs.bzl", BazelChangeKind::Macro, "pkg"),
                change("sub/.bazelrc", BazelChangeKind::Workspace, ""),
            ]
        );
    }

    #[test]
    fn bazel_changes_macro_package_is_the_nearest_build_directory_above() {
        let changed = vec![PathBuf::from("a/b/c/d/defs.bzl")];
        let found = bazel_changes(&changed, &|dir| dir == "a" || dir == "a/b");
        assert_eq!(found[0].package, "a/b");
    }

    #[test]
    fn bazel_changes_macro_without_a_build_directory_has_the_root_package() {
        let changed = vec![PathBuf::from("tools/defs.bzl"), PathBuf::from("defs.bzl")];
        let found = bazel_changes(&changed, &|_| false);
        assert!(found.iter().all(|c| c.package.is_empty()), "{found:?}");
    }

    #[test]
    fn bazel_changes_lists_a_path_once() {
        let changed = vec![PathBuf::from("pkg/BUILD"), PathBuf::from("pkg/BUILD")];
        assert_eq!(bazel_changes(&changed, &|_| false).len(), 1);
    }

    #[test]
    fn bazel_changes_ignores_other_files() {
        let changed = vec![
            PathBuf::from("src/a.ts"),
            PathBuf::from("package.json"),
            PathBuf::from("Cargo.lock"),
            PathBuf::from("BUILD.txt"),
        ];
        assert!(bazel_changes(&changed, &|_| false).is_empty());
    }

    #[test]
    fn bazel_change_kind_names() {
        assert_eq!(BazelChangeKind::Build.as_str(), "build");
        assert_eq!(BazelChangeKind::Workspace.as_str(), "workspace");
        assert_eq!(BazelChangeKind::Macro.as_str(), "macro");
    }

    #[test]
    fn is_bazel_file_matches_bazel_files_only() {
        for path in ["BUILD", "a/BUILD.bazel", "MODULE.bazel", "x/defs.bzl"] {
            assert!(is_bazel_file(Path::new(path)), "{path}");
        }
        for path in ["package.json", "Cargo.lock", "pnpm-lock.yaml", "a.ts"] {
            assert!(!is_bazel_file(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn deopt_keeps_the_kind_of_its_manifest() {
        let changed = vec![PathBuf::from("pkg/BUILD"), PathBuf::from("package.json")];
        let read = |_: &Path| Some("{}".to_string());
        let deopts = resolve_manifest_changes(&changed, &read, &read).deopts;
        assert_eq!(deopts.len(), 2);
        assert_eq!(deopts[0].kind, ManifestKind::BazelBuild);
        assert_eq!(deopts[1].kind, ManifestKind::PackageJson);
    }
}
