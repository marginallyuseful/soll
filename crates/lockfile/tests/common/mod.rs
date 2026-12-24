use std::collections::HashMap;
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, ImporterChange, ManifestResolution};

pub type Files<'a> = HashMap<&'a str, (Option<&'a str>, Option<&'a str>)>;

pub const PACKAGE_JSON: &str = "{\"name\":\"@demo/a\"}";

pub fn lockfile(dir: &str, dependency: Option<&str>) -> String {
    let entry = match dependency {
        None => " {}\n".to_string(),
        Some(name) => format!(
            "\n    devDependencies:\n      '{name}':\n        specifier: ^1.0.0\n        version: 1.0.0\n"
        ),
    };
    format!("lockfileVersion: '9.0'\n\nimporters:\n\n  {dir}:{entry}\npackages: {{}}\n")
}

pub fn resolve(path: &str, files: &Files) -> ManifestResolution {
    let changed = vec![PathBuf::from(path)];
    let read = |side: usize, p: &Path| -> Option<String> {
        let pair = files.get(p.to_str()?)?;
        let text = if side == 0 { pair.0 } else { pair.1 };
        text.map(str::to_string)
    };
    resolve_manifest_changes(&changed, &|p: &Path| read(0, p), &|p: &Path| read(1, p))
}

pub fn added_dependency<'a>(dir: &'a str, name: &str, extra: &[(&'a str, &'a str)]) -> Files<'a> {
    let base = Box::leak(lockfile(dir, None).into_boxed_str());
    let current = Box::leak(lockfile(dir, Some(name)).into_boxed_str());
    let mut files: Files = HashMap::new();
    files.insert("pnpm-lock.yaml", (Some(base), Some(current)));
    let manifest = if dir == "." {
        "package.json".to_string()
    } else {
        format!("{dir}/package.json")
    };
    files.insert(
        Box::leak(manifest.into_boxed_str()),
        (Some(PACKAGE_JSON), Some(PACKAGE_JSON)),
    );
    for (path, text) in extra {
        files.insert(path, (Some(text), Some(text)));
    }
    files
}

pub fn change(resolution: &ManifestResolution) -> &ImporterChange {
    assert_eq!(
        resolution.importer_changes.len(),
        1,
        "{:?}",
        resolution.importer_changes
    );
    assert!(resolution.deopts.is_empty(), "{:?}", resolution.deopts);
    &resolution.importer_changes[0]
}

pub fn selects_all(name: &str, tsconfig: Option<&str>) -> bool {
    let extra: Vec<(&str, &str)> = tsconfig
        .map(|text| ("packages/a/tsconfig.json", text))
        .into_iter()
        .collect();
    let files = added_dependency("packages/a", name, &extra);
    change(&resolve("pnpm-lock.yaml", &files)).all_files
}

pub fn package_json_files<'a>(
    base: &'a str,
    current: &'a str,
    tsconfig: Option<&'a str>,
) -> Files<'a> {
    let mut files: Files = HashMap::new();
    files.insert("packages/a/package.json", (Some(base), Some(current)));
    if let Some(text) = tsconfig {
        files.insert("packages/a/tsconfig.json", (Some(text), Some(text)));
    }
    files
}
