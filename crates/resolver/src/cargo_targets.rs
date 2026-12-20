//! Cargo targets of a package: root file, kind and name.
//!
//! Applies Cargo's target auto-discovery (`src/lib.rs`, `src/main.rs`,
//! `src/bin/`, `tests/`, `benches/`, `examples/`, `build.rs`) and the target
//! sections of `Cargo.toml` (`[lib]`, `[[bin]]`, `[[test]]`, `[[bench]]`,
//! `[[example]]`, `autobins` and its siblings). Reads only the manifest and
//! the directory listings through the [`Vfs`]; it does not run Cargo.
//!
//! Both the Rust resolver (every target root is a module root) and the
//! nextest filter enricher (the binary name of a test target) use it.

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use soll_core::vfs::Vfs;

/// The kind of a Cargo target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TargetKind {
    /// The library target.
    Lib,
    /// A binary target.
    Bin,
    /// An integration test target.
    Test,
    /// A benchmark target.
    Bench,
    /// An example target.
    Example,
    /// The build script (`build.rs`).
    BuildScript,
}

/// One Cargo target of a package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CargoTarget {
    /// The kind of the target.
    pub kind: TargetKind,
    /// The target name as Cargo reports it (`build-script-build` for build scripts).
    pub name: String,
    /// Absolute path of the root file, joined from the package directory.
    pub root: PathBuf,
}

#[derive(Deserialize, Default)]
struct Manifest {
    package: Option<Package>,
    workspace: Option<Workspace>,
    lib: Option<TargetEntry>,
    #[serde(default)]
    bin: Vec<TargetEntry>,
    #[serde(default)]
    test: Vec<TargetEntry>,
    #[serde(default)]
    bench: Vec<TargetEntry>,
    #[serde(default)]
    example: Vec<TargetEntry>,
}

#[derive(Deserialize, Default)]
struct Workspace {
    package: Option<WorkspacePackage>,
}

#[derive(Deserialize, Default)]
struct WorkspacePackage {
    edition: Option<String>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    edition: Option<Inheritable>,
    build: Option<StringOrBool>,
    autolib: Option<bool>,
    autobins: Option<bool>,
    autotests: Option<bool>,
    autoexamples: Option<bool>,
    autobenches: Option<bool>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Inheritable {
    Value(String),
    Workspace {
        #[allow(dead_code)]
        workspace: bool,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StringOrBool {
    Bool(bool),
    Path(String),
}

#[derive(Deserialize, Default)]
struct TargetEntry {
    name: Option<String>,
    path: Option<String>,
}

/// Returns the Cargo targets of the package whose manifest is in `package_dir`.
///
/// Returns an empty list when the manifest is missing, unparsable or has no
/// `[package]` table. Explicit targets whose path cannot be derived (Cargo
/// rejects those manifests) are skipped. The list is sorted by kind, name
/// and root.
pub fn cargo_targets(package_dir: &Path, vfs: &dyn Vfs) -> Vec<CargoTarget> {
    let Some(manifest) = read_manifest(&package_dir.join("Cargo.toml"), vfs) else {
        return Vec::new();
    };
    let Some(package) = manifest.package.as_ref() else {
        return Vec::new();
    };
    let edition_2015 = edition_of(package, package_dir, vfs)
        .as_deref()
        .unwrap_or("2015")
        == "2015";

    let mut targets = Vec::new();
    collect_lib(&manifest, package, package_dir, vfs, &mut targets);
    collect_bins(
        &manifest,
        package,
        package_dir,
        edition_2015,
        vfs,
        &mut targets,
    );
    for (kind, dir, entries, auto) in [
        (TargetKind::Test, "tests", &manifest.test, package.autotests),
        (
            TargetKind::Bench,
            "benches",
            &manifest.bench,
            package.autobenches,
        ),
        (
            TargetKind::Example,
            "examples",
            &manifest.example,
            package.autoexamples,
        ),
    ] {
        let inferred = infer_from_directory(&package_dir.join(dir), vfs);
        targets.extend(merge_targets(
            kind,
            entries,
            inferred,
            auto,
            edition_2015,
            package_dir,
            |_| None,
        ));
    }
    collect_build_script(package, package_dir, vfs, &mut targets);

    targets.sort();
    targets.dedup();
    targets
}

/// Returns the `[package] name` of the manifest in `package_dir`.
pub fn package_name(package_dir: &Path, vfs: &dyn Vfs) -> Option<String> {
    read_manifest(&package_dir.join("Cargo.toml"), vfs)?
        .package
        .map(|p| p.name)
}

/// Returns the nearest ancestor directory of `file` (up to `stop`, inclusive)
/// that holds a `Cargo.toml` with a `[package]` table.
pub fn package_dir_of(file: &Path, stop: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    let mut dir = file.parent()?;
    loop {
        let manifest = dir.join("Cargo.toml");
        if vfs.is_file(&manifest)
            && read_manifest(&manifest, vfs).is_some_and(|m| m.package.is_some())
        {
            return Some(dir.to_path_buf());
        }
        if dir == stop {
            return None;
        }
        dir = dir.parent()?;
    }
}

fn read_manifest(path: &Path, vfs: &dyn Vfs) -> Option<Manifest> {
    let text = vfs.read_to_string(path).ok()?;
    toml::from_str(&text).ok()
}

fn edition_of(package: &Package, package_dir: &Path, vfs: &dyn Vfs) -> Option<String> {
    match package.edition.as_ref()? {
        Inheritable::Value(edition) => Some(edition.clone()),
        Inheritable::Workspace { .. } => {
            let mut dir = Some(package_dir);
            while let Some(d) = dir {
                if let Some(workspace) =
                    read_manifest(&d.join("Cargo.toml"), vfs).and_then(|m| m.workspace)
                {
                    return workspace.package.and_then(|p| p.edition);
                }
                dir = d.parent();
            }
            None
        }
    }
}

fn collect_lib(
    manifest: &Manifest,
    package: &Package,
    package_dir: &Path,
    vfs: &dyn Vfs,
    out: &mut Vec<CargoTarget>,
) {
    let default_root = package_dir.join("src/lib.rs");
    let root = match &manifest.lib {
        Some(lib) => lib
            .path
            .as_ref()
            .map_or(default_root, |p| normalize(&package_dir.join(p))),
        None => {
            if package.autolib == Some(false) || !vfs.is_file(&default_root) {
                return;
            }
            default_root
        }
    };
    let name = manifest
        .lib
        .as_ref()
        .and_then(|l| l.name.clone())
        .unwrap_or_else(|| package.name.replace('-', "_"));
    out.push(CargoTarget {
        kind: TargetKind::Lib,
        name,
        root,
    });
}

fn collect_bins(
    manifest: &Manifest,
    package: &Package,
    package_dir: &Path,
    edition_2015: bool,
    vfs: &dyn Vfs,
    out: &mut Vec<CargoTarget>,
) {
    let mut inferred = Vec::new();
    let main = package_dir.join("src/main.rs");
    if vfs.is_file(&main) {
        inferred.push((package.name.clone(), main));
    }
    inferred.extend(infer_from_directory(&package_dir.join("src/bin"), vfs));

    let has_lib = manifest.lib.is_some() || vfs.is_file(&package_dir.join("src/lib.rs"));
    let legacy: Vec<(PathBuf, bool)> = ["src/main.rs", "src/bin/main.rs"]
        .iter()
        .map(|p| package_dir.join(p))
        .map(|p| {
            let exists = vfs.is_file(&p);
            (p, exists)
        })
        .collect();
    let legacy_named = |name: &str| {
        let path = package_dir.join("src").join(format!("{name}.rs"));
        (!has_lib && vfs.is_file(&path)).then_some(path)
    };
    out.extend(merge_targets(
        TargetKind::Bin,
        &manifest.bin,
        inferred,
        package.autobins,
        edition_2015,
        package_dir,
        |name| {
            legacy_named(name).or_else(|| {
                legacy
                    .iter()
                    .find(|(_, exists)| *exists)
                    .map(|(p, _)| p.clone())
            })
        },
    ));
}

fn collect_build_script(
    package: &Package,
    package_dir: &Path,
    vfs: &dyn Vfs,
    out: &mut Vec<CargoTarget>,
) {
    let root = match &package.build {
        Some(StringOrBool::Bool(false)) => return,
        Some(StringOrBool::Path(p)) => normalize(&package_dir.join(p)),
        _ => {
            let default = package_dir.join("build.rs");
            if !vfs.is_file(&default) {
                return;
            }
            default
        }
    };
    out.push(CargoTarget {
        kind: TargetKind::BuildScript,
        name: "build-script-build".to_owned(),
        root,
    });
}

fn merge_targets(
    kind: TargetKind,
    explicit: &[TargetEntry],
    inferred: Vec<(String, PathBuf)>,
    auto: Option<bool>,
    edition_2015: bool,
    package_dir: &Path,
    legacy_path: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<CargoTarget> {
    if explicit.is_empty() {
        return if auto == Some(false) {
            Vec::new()
        } else {
            inferred
                .into_iter()
                .map(|(name, root)| CargoTarget { kind, name, root })
                .collect()
        };
    }

    let mut targets = Vec::new();
    for entry in explicit {
        let Some(name) = entry.name.clone() else {
            continue;
        };
        let root = match &entry.path {
            Some(p) => Some(normalize(&package_dir.join(p))),
            None => inferred
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, p)| p.clone())
                .or_else(|| legacy_path(&name)),
        };
        if let Some(root) = root {
            targets.push(CargoTarget { kind, name, root });
        }
    }

    let discover = auto.unwrap_or(!edition_2015);
    if discover {
        let declared: Vec<CargoTarget> = targets.clone();
        for (name, root) in inferred {
            let taken = declared.iter().any(|t| t.name == name || t.root == root);
            if !taken {
                targets.push(CargoTarget { kind, name, root });
            }
        }
    }
    targets
}

fn infer_from_directory(dir: &Path, vfs: &dyn Vfs) -> Vec<(String, PathBuf)> {
    let Ok(entries) = vfs.read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in entries {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if vfs.is_dir(&path) {
            let main = path.join("main.rs");
            if vfs.is_file(&main) {
                out.push((file_name.to_owned(), main));
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                out.push((stem.to_owned(), path.clone()));
            }
        }
    }
    out.sort();
    out
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
