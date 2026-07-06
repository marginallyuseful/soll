//! Dependency-manifest path classification.
//!
//! Recognises paths that describe a project's external dependencies —
//! JS lockfiles, `package.json`, and `Cargo.lock` — so the `affected`
//! pipeline can treat them specially instead of as inert, un-importable
//! source files (see `docs/briefs/f1-lockfile-deopt.md`, F-1).

use std::path::Path;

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
}
