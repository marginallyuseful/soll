use std::path::{Path, PathBuf};

use cargo_toml::Manifest;
use soll_core::{
    vfs::Vfs,
    workspace::{WorkspacePackage, WorkspaceTopology},
};

use crate::cargo::{
    build_package, extract_crate_metadata, inherited_dependencies, normalise_name,
    parse_member_manifest, CargoCrateMap, InheritedDependencies,
};

fn read_root_manifest(root: &Path, vfs: &dyn Vfs) -> Option<Manifest> {
    let manifest_path = root.join("Cargo.toml");
    if !vfs.is_file(&manifest_path) {
        return None;
    }
    let content = vfs.read_to_string(&manifest_path).ok()?;
    Manifest::from_str(&content).ok()
}

pub fn legacy_cargo_topology(root: &Path, vfs: &dyn Vfs) -> WorkspaceTopology {
    let Some(manifest) = read_root_manifest(root, vfs) else {
        return WorkspaceTopology::empty();
    };
    if manifest.workspace.is_none() && manifest.package.is_none() {
        return WorkspaceTopology::empty();
    }
    WorkspaceTopology::new(
        root.to_path_buf(),
        packages_of_manifest(root, &manifest, vfs),
    )
}

pub fn legacy_cargo_packages(root: &Path, vfs: &dyn Vfs) -> Vec<WorkspacePackage> {
    read_root_manifest(root, vfs)
        .map(|manifest| packages_of_manifest(root, &manifest, vfs))
        .unwrap_or_default()
}

fn packages_of_manifest(root: &Path, manifest: &Manifest, vfs: &dyn Vfs) -> Vec<WorkspacePackage> {
    if let Some(workspace) = &manifest.workspace {
        let mut packages = Vec::new();
        for pattern in &workspace.members {
            if pattern.contains('*') {
                expand_glob_member(root, pattern, vfs, &mut packages);
            } else if let Some(package) = resolve_member(root, pattern, vfs) {
                packages.push(package);
            }
        }
        packages
    } else if let Some(package) = &manifest.package {
        vec![build_package(package.name(), PathBuf::from("."), root, vfs)]
    } else {
        Vec::new()
    }
}

fn expand_glob_member(
    root: &Path,
    pattern: &str,
    vfs: &dyn Vfs,
    packages: &mut Vec<WorkspacePackage>,
) {
    for (rel_path, member_manifest) in glob_member_dirs(root, pattern, vfs) {
        if let Some(package) = parse_member_manifest(root, &rel_path, &member_manifest, vfs) {
            packages.push(package);
        }
    }
}

fn glob_member_dirs(root: &Path, pattern: &str, vfs: &dyn Vfs) -> Vec<(PathBuf, PathBuf)> {
    let prefix = pattern.rsplit_once('/').map_or("", |(prefix, _)| prefix);
    let search_dir = if prefix.is_empty() {
        root.to_path_buf()
    } else {
        root.join(prefix)
    };
    let Ok(entries) = vfs.read_dir(&search_dir) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| vfs.is_dir(entry))
        .filter_map(|entry| {
            let member_manifest = entry.join("Cargo.toml");
            vfs.is_file(&member_manifest).then(|| {
                let rel_path = entry
                    .strip_prefix(root)
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|_| entry.clone());
                (rel_path, member_manifest)
            })
        })
        .collect()
}

fn resolve_member(root: &Path, rel_path: &str, vfs: &dyn Vfs) -> Option<WorkspacePackage> {
    let manifest_path = root.join(rel_path).join("Cargo.toml");
    if !vfs.is_file(&manifest_path) {
        return None;
    }
    parse_member_manifest(root, &PathBuf::from(rel_path), &manifest_path, vfs)
}

pub fn legacy_cargo_crate_map(root: &Path, vfs: &dyn Vfs) -> CargoCrateMap {
    let mut map = CargoCrateMap::new();
    let Some(manifest) = read_root_manifest(root, vfs) else {
        return map;
    };
    let inherited = inherited_dependencies(root, Some(&manifest));
    if let Some(workspace) = &manifest.workspace {
        for pattern in &workspace.members {
            if pattern.contains('*') {
                for (rel_path, _) in glob_member_dirs(root, pattern, vfs) {
                    let rel_path = rel_path.to_string_lossy();
                    collect_member_metadata(root, &rel_path, inherited, vfs, &mut map);
                }
            } else {
                collect_member_metadata(root, pattern, inherited, vfs, &mut map);
            }
        }
    } else if let Some(package) = &manifest.package {
        if let Some(meta) = extract_crate_metadata(root, &manifest, None) {
            map.insert(normalise_name(package.name()), meta);
        }
    }
    map
}

fn collect_member_metadata(
    root: &Path,
    rel_path: &str,
    inherited: Option<InheritedDependencies<'_>>,
    vfs: &dyn Vfs,
    map: &mut CargoCrateMap,
) {
    let crate_dir = root.join(rel_path);
    let manifest_path = crate_dir.join("Cargo.toml");
    if !vfs.is_file(&manifest_path) {
        return;
    }
    let Ok(content) = vfs.read_to_string(&manifest_path) else {
        return;
    };
    let Ok(manifest) = Manifest::from_str(&content) else {
        return;
    };
    let Some(package) = manifest.package.as_ref() else {
        return;
    };
    if let Some(meta) = extract_crate_metadata(&crate_dir, &manifest, inherited) {
        map.insert(normalise_name(package.name()), meta);
    }
}
