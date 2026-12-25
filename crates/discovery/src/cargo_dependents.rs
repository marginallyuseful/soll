use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cargo_toml::{Dependency, DepsSet, Manifest};
use soll_core::{path::normalize_path, vfs::Vfs};

use crate::cargo::{cargo_member_dirs, normalise_name, read_manifest};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CargoDependents {
    pub package: Option<PathBuf>,
    pub dependents: Vec<PathBuf>,
}

type PatchTargets = Vec<(String, PathBuf)>;

pub fn cargo_dependents(root: &Path, vfs: &dyn Vfs, package_dir: &Path) -> Option<CargoDependents> {
    let root = normalize_path(root);
    if !vfs.is_file(&root.join("Cargo.toml")) {
        return Some(CargoDependents::default());
    }
    let graph = package_graph(&root, vfs)?;
    let package = normalize_path(package_dir);
    if !graph.contains_key(&package) {
        return Some(CargoDependents::default());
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
    Some(CargoDependents {
        package: Some(package),
        dependents,
    })
}

fn package_graph(root: &Path, vfs: &dyn Vfs) -> Option<HashMap<PathBuf, Vec<PathBuf>>> {
    let root_manifest = read_manifest(&root.join("Cargo.toml"), vfs)?;
    let patches = patch_targets(&root_manifest, root)?;
    let mut queue = cargo_member_dirs(root, vfs)?;
    let mut graph = HashMap::new();
    while let Some(dir) = queue.pop() {
        if graph.contains_key(&dir) {
            continue;
        }
        let manifest = read_manifest(&dir.join("Cargo.toml"), vfs)?;
        manifest.package.as_ref()?;
        let targets = dependency_targets(&manifest, &dir, root, &root_manifest, &patches)?;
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
    patches: &PatchTargets,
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
            Dependency::Detailed(detail) => match detail.path.as_deref() {
                Some(path) => targets.push(normalize_path(&base.join(path))),
                None => {
                    let name = detail.package.as_deref().unwrap_or(key);
                    targets.extend(patched_dirs(patches, name));
                }
            },
            Dependency::Simple(_) => targets.extend(patched_dirs(patches, key)),
        }
    }
    Some(targets)
}

fn patched_dirs(patches: &PatchTargets, name: &str) -> Vec<PathBuf> {
    let name = normalise_name(name);
    patches
        .iter()
        .filter(|(patched, _)| *patched == name)
        .map(|(_, dir)| dir.clone())
        .collect()
}

#[allow(deprecated)]
fn patch_targets(root_manifest: &Manifest, root: &Path) -> Option<PatchTargets> {
    let patched = root_manifest
        .patch
        .values()
        .flatten()
        .map(|(key, dependency)| (key.as_str(), dependency));
    let replaced = root_manifest
        .replace
        .iter()
        .map(|(key, dependency)| (replaced_name(key), dependency));
    let mut targets = Vec::new();
    for (key, dependency) in patched.chain(replaced) {
        match dependency {
            Dependency::Inherited(_) => return None,
            Dependency::Detailed(detail) => {
                if let Some(path) = detail.path.as_deref() {
                    let name = detail.package.as_deref().unwrap_or(key);
                    targets.push((normalise_name(name), normalize_path(&root.join(path))));
                }
            }
            Dependency::Simple(_) => {}
        }
    }
    Some(targets)
}

fn replaced_name(spec: &str) -> &str {
    let Some((url, rest)) = spec.rsplit_once('#') else {
        return spec.split(':').next().unwrap_or(spec);
    };
    match rest.split_once(':') {
        Some((name, _)) => name,
        None => url.rsplit('/').next().unwrap_or(url),
    }
}
