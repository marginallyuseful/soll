use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cargo_toml::{Dependency, DepsSet, Manifest};
use soll_core::{path::normalize_path, vfs::Vfs};

use crate::cargo::{cargo_member_dirs, read_manifest};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CargoDependents {
    pub package: Option<PathBuf>,
    pub dependents: Vec<PathBuf>,
    pub reaches_override: bool,
}

pub fn cargo_dependents(root: &Path, vfs: &dyn Vfs, package_dir: &Path) -> Option<CargoDependents> {
    let root = normalize_path(root);
    let package = normalize_path(package_dir);
    let mut graph = HashMap::new();
    let mut overrides = HashSet::new();
    for workspace in workspace_dirs(&root, vfs, &package)? {
        let manifest = read_manifest(&workspace.join("Cargo.toml"), vfs)?;
        let targets = override_targets(&manifest, &workspace, vfs)?;
        graph.extend(package_graph(&workspace, vfs, &manifest, &targets, false)?);
        overrides.extend(targets);
    }
    if !graph.contains_key(&package) {
        // A removed package has no files. A package outside the scan has unknown dependents.
        let has_manifest = vfs.is_file(&package.join("Cargo.toml"));
        return (!has_manifest).then(CargoDependents::default);
    }

    let mut dependents: HashSet<PathBuf> = HashSet::new();
    let mut frontier = vec![package.clone()];
    while let Some(dir) = frontier.pop() {
        for (candidate, targets) in &graph {
            if targets.contains(&dir)
                && candidate != &package
                && dependents.insert(candidate.clone())
            {
                frontier.push(candidate.clone());
            }
        }
    }
    let mut dependents: Vec<PathBuf> = dependents.into_iter().collect();
    dependents.sort();
    let reaches_override = std::iter::once(&package)
        .chain(&dependents)
        .any(|dir| overrides.contains(dir));
    Some(CargoDependents {
        package: Some(package),
        dependents,
        reaches_override,
    })
}

pub fn cargo_path_dependencies(
    root: &Path,
    vfs: &dyn Vfs,
) -> Option<HashMap<PathBuf, Vec<PathBuf>>> {
    let root = normalize_path(root);
    let mut graph = HashMap::new();
    for workspace in workspace_dirs(&root, vfs, &root)? {
        let manifest = read_manifest(&workspace.join("Cargo.toml"), vfs)?;
        let targets = override_targets(&manifest, &workspace, vfs)?;
        graph.extend(package_graph(&workspace, vfs, &manifest, &targets, true)?);
    }
    Some(graph)
}

fn workspace_dirs(root: &Path, vfs: &dyn Vfs, package: &Path) -> Option<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    if vfs.is_file(&root.join("Cargo.toml")) {
        dirs.push(root.to_path_buf());
    }
    for dir in package
        .ancestors()
        .take_while(|dir| dir.starts_with(root) && *dir != root)
    {
        let path = dir.join("Cargo.toml");
        if vfs.is_file(&path) && read_manifest(&path, vfs)?.workspace.is_some() {
            dirs.push(dir.to_path_buf());
        }
    }
    Some(dirs)
}

fn package_graph(
    root: &Path,
    vfs: &dyn Vfs,
    root_manifest: &Manifest,
    overrides: &HashSet<PathBuf>,
    missing_has_no_links: bool,
) -> Option<HashMap<PathBuf, Vec<PathBuf>>> {
    let mut queue = cargo_member_dirs(root, vfs)?;
    queue.extend(overrides.iter().cloned());
    let mut named = Vec::new();
    for dir in overrides {
        // An override of a folder that does not exist has no files to link.
        if missing_has_no_links && !vfs.is_dir(dir) {
            continue;
        }
        let manifest = read_manifest(&dir.join("Cargo.toml"), vfs)?;
        named.extend(manifest.package.map(|package| (dir.clone(), package.name)));
    }
    let mut graph = HashMap::new();
    while let Some(dir) = queue.pop() {
        if graph.contains_key(&dir) {
            continue;
        }
        // A path dependency without a manifest, as after a removed member, has no links to follow.
        if missing_has_no_links && !vfs.is_file(&dir.join("Cargo.toml")) {
            graph.insert(dir, Vec::new());
            continue;
        }
        let manifest = read_manifest(&dir.join("Cargo.toml"), vfs)?;
        manifest.package.as_ref()?;
        let targets = dependency_targets(&manifest, &dir, root, root_manifest, &named)?;
        queue.extend(targets.iter().cloned());
        graph.insert(dir, targets);
    }
    Some(graph)
}

fn dependency_targets(
    manifest: &Manifest,
    dir: &Path,
    root: &Path,
    root_manifest: &Manifest,
    overridden: &[(PathBuf, String)],
) -> Option<Vec<PathBuf>> {
    let mut sets: Vec<&DepsSet> = vec![
        &manifest.dependencies,
        &manifest.dev_dependencies,
        &manifest.build_dependencies,
    ];
    for target in manifest.target.values() {
        sets.extend([
            &target.dependencies,
            &target.dev_dependencies,
            &target.build_dependencies,
        ]);
    }
    let workspace_dependencies = root_manifest.workspace.as_ref().map(|w| &w.dependencies);

    let mut targets = Vec::new();
    for (key, dependency) in sets.into_iter().flatten() {
        let (dependency, base) = match dependency {
            Dependency::Inherited(_) => (workspace_dependencies?.get(key)?, root),
            other => (other, dir),
        };
        match dependency {
            Dependency::Inherited(_) => return None,
            Dependency::Detailed(detail) if detail.path.is_some() => {
                targets.extend(
                    detail
                        .path
                        .as_deref()
                        .map(|p| normalize_path(&base.join(p))),
                );
            }
            // A dependency from a registry or git that a `[patch]`, `[replace]` or config path
            // redirects to a folder. The folder is a link target, also when it is no member.
            Dependency::Detailed(detail) => {
                let name = detail.package.as_deref().unwrap_or(key.as_str());
                targets.extend(
                    overridden
                        .iter()
                        .filter(|(_, n)| n == name)
                        .map(|(d, _)| d.clone()),
                );
            }
            Dependency::Simple(_) => {
                targets.extend(
                    overridden
                        .iter()
                        .filter(|(_, n)| n == key)
                        .map(|(d, _)| d.clone()),
                );
            }
        }
    }
    Some(targets)
}

#[allow(deprecated)]
pub(crate) fn override_targets(
    root_manifest: &Manifest,
    root: &Path,
    vfs: &dyn Vfs,
) -> Option<HashSet<PathBuf>> {
    let mut targets = HashSet::new();
    let patched = root_manifest.patch.values().flat_map(|set| set.values());
    for dependency in patched.chain(root_manifest.replace.values()) {
        match dependency {
            Dependency::Inherited(_) => return None,
            Dependency::Detailed(detail) => {
                targets.extend(
                    detail
                        .path
                        .as_deref()
                        .map(|p| normalize_path(&root.join(p))),
                );
            }
            Dependency::Simple(_) => {}
        }
    }
    for name in ["config.toml", "config"] {
        let path = root.join(".cargo").join(name);
        if !vfs.is_file(&path) {
            continue;
        }
        let config: toml::Table = vfs.read_to_string(&path).ok()?.parse().ok()?;
        if config.contains_key("include") {
            return None;
        }
        let patched = config
            .get("patch")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|registries| registries.iter())
            .filter_map(|(_, registry)| registry.as_table())
            .flat_map(|registry| registry.iter())
            .filter_map(|(_, dependency)| dependency.get("path"));
        let overridden = config
            .get("paths")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten();
        for path in patched.chain(overridden) {
            targets.insert(normalize_path(&root.join(path.as_str()?)));
        }
    }
    Some(targets)
}
