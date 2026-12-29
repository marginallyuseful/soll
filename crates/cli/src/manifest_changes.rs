use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process;

use crate::base_blob::{BaseRead, BaseReadErrors};
use soll_core::path::normalize_path;
use soll_core::vfs::OsFs;
use soll_discovery::cargo::cargo_member_dirs;
use soll_discovery::cargo_dependents::{cargo_dependents, cargo_path_dependencies};
use soll_discovery::cargo_selection::{
    cargo_findings, is_cargo_dependency_file, CargoFinding, CargoSelection,
};
use soll_lockfile::manifest::{
    CargoPackageLinks, CargoPackageScope, Deopt, DeoptScope, LazyCargoLinks, LinkCheck,
    ManifestKind,
};
use soll_resolver::cargo_targets::cargo_targets;

/// Resolves the set of changed external packages by auto-detecting
/// dependency-manifest changes among the root-relative `changed` paths.
///
/// Any changed path that classifies as a precisely-diffable lockfile
/// ([`soll_lockfile::manifest`]) is diffed against its base pre-image
/// (from `base`, defaulting to `HEAD`) with no explicit lockfile flag needed —
/// this is what closes F-1 for the default `soll affected --changed
/// <lockfile>` / `--base <ref>` invocations. Manifests that cannot be
/// diffed precisely are returned as [`Deopt`](soll_lockfile::manifest::Deopt)
/// records instead.
///
/// Config (`[affected] manifest-deopt` in `soll.toml`) is the sole
/// enable/disable mechanism for this behavior — there is no CLI flag.
/// When `manifest_deopt_enabled` is `false`, returns empty results
/// unconditionally (opting fully out of F-1 handling).
pub fn resolve_changed_packages(
    changed: &[PathBuf],
    base: Option<&str>,
    manifest_deopt_enabled: bool,
    root: &Path,
    errors: &BaseReadErrors,
) -> (HashSet<String>, Vec<soll_lockfile::manifest::Deopt>) {
    let mut changed_packages = HashSet::new();
    let mut deopts: Vec<soll_lockfile::manifest::Deopt> = Vec::new();

    if manifest_deopt_enabled && !changed.is_empty() {
        let read_base = |p: &Path| base_text(base, root, &p.to_string_lossy(), errors);
        let read_current = |p: &Path| std::fs::read_to_string(root.join(p)).ok();
        let (cargo_paths, other_paths): (Vec<PathBuf>, Vec<PathBuf>) =
            changed.iter().cloned().partition(|path| {
                base.is_some() && is_cargo_dependency_file(path) && !is_deleted_lock(path, root)
            });
        let resolution = soll_lockfile::manifest::resolve_manifest_changes(
            &other_paths,
            &read_base,
            &read_current,
        );
        changed_packages.extend(resolution.changed_packages);
        deopts.extend(widen_to_cargo_dependents(resolution.deopts, root));
        if !cargo_paths.is_empty() {
            let prefetched = base.map(|base| git_show_many(base, &cargo_paths));
            let read_cargo_base = |p: &Path| {
                let known = prefetched.as_ref().and_then(|found| found.get(p));
                match known {
                    Some(Some(text)) => Some(text.clone()),
                    _ => read_base(p).or_else(|| added_file_base(base, root, &p.to_string_lossy())),
                }
            };
            let findings = cargo_findings(root, &OsFs, &cargo_paths, &read_cargo_base);
            deopts.extend(deopts_of_findings(findings, root));
        }
    }

    (changed_packages, with_package_targets(deopts, root))
}

fn with_package_targets(deopts: Vec<Deopt>, root: &Path) -> Vec<Deopt> {
    let root = normalize_path(root);
    let is_cargo = |deopt: &Deopt| {
        matches!(
            deopt.kind,
            ManifestKind::CargoToml | ManifestKind::CargoLock | ManifestKind::BuildScript
        ) && matches!(deopt.scope, DeoptScope::Package(_))
    };
    if !deopts.iter().any(is_cargo) {
        return deopts;
    }
    let shared: std::sync::Arc<std::sync::OnceLock<WorkspaceLinks>> =
        std::sync::Arc::new(std::sync::OnceLock::new());
    let link_check = link_checker(&root);
    let tables = ManifestTables::default();
    let mut override_files: HashMap<PathBuf, bool> = HashMap::new();
    deopts
        .into_iter()
        .map(|deopt| {
            let DeoptScope::Package(prefix) = &deopt.scope else {
                return deopt;
            };
            if !is_cargo(&deopt) {
                return deopt;
            }
            let dir = normalize_path(&root.join(prefix));
            let mut roots = Vec::new();
            let Some(targets) = explicit_targets(&dir, &tables) else {
                return Deopt {
                    reason: UNREADABLE_TARGETS.to_string(),
                    scope: DeoptScope::Workspace,
                    ..deopt
                };
            };
            for target in targets {
                let target_root = normalize_path(&target.root);
                let Some(path) = relative_to(&root, &target_root) else {
                    return Deopt {
                        reason: "a Cargo target file is outside the repository".to_string(),
                        scope: DeoptScope::Workspace,
                        ..deopt
                    };
                };
                if link_check.crosses(&path) {
                    return Deopt {
                        reason: "a Cargo target file crosses a symbolic link".to_string(),
                        scope: DeoptScope::Workspace,
                        ..deopt
                    };
                }
                if !target_root.starts_with(&dir) {
                    roots.push(path);
                }
            }
            roots.sort();
            roots.dedup();
            let scope = DeoptScope::CargoPackage(CargoPackageScope {
                prefix: prefix.clone(),
                roots,
                may_have_path_dependencies: tables
                    .get(&dir)
                    .is_none_or(|table| table_names_path_dependency(&table))
                    || may_have_overrides(&root, &dir, &mut override_files),
                link_check: link_check.clone(),
                links: LazyCargoLinks::new({
                    let shared = shared.clone();
                    let root = root.clone();
                    let link_check = link_check.clone();
                    let tables = tables.clone();
                    move || {
                        let shared = shared.get_or_init(|| workspace_links(&root));
                        package_links(shared, &root, &dir, &link_check, &tables)
                    }
                }),
            });
            Deopt { scope, ..deopt }
        })
        .collect()
}

fn link_checker(root: &Path) -> LinkCheck {
    let root = root.to_path_buf();
    let folders: std::sync::Mutex<std::collections::HashMap<String, bool>> = Default::default();
    let is_link = move |path: &str| {
        std::fs::symlink_metadata(root.join(path))
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
    };
    LinkCheck::new(move |path| {
        if is_link(path) {
            return true;
        }
        let Some((folder, _)) = path.rsplit_once('/') else {
            return false;
        };
        let known = folders.lock().ok().and_then(|map| map.get(folder).copied());
        if let Some(known) = known {
            return known;
        }
        let mut found = false;
        let mut end = 0;
        while let Some(at) = folder[end..].find('/') {
            end += at;
            found |= is_link(&folder[..end]);
            end += 1;
        }
        found |= is_link(folder);
        if let Ok(mut map) = folders.lock() {
            map.insert(folder.to_string(), found);
        }
        found
    })
}

struct WorkspaceLinks {
    links: Option<std::collections::HashMap<std::path::PathBuf, Vec<std::path::PathBuf>>>,
    packages: std::sync::Arc<Vec<String>>,
}

const UNREADABLE_TARGETS: &str = "the Cargo targets of a package cannot be read";
const UNREADABLE_LINKS: &str = "the path dependencies of the workspace cannot be read";

/// The parsed manifests of one call. A manifest is read and parsed once, whoever asks.
/// `None` stands for a manifest that is unreadable or does not parse.
#[derive(Clone, Default)]
struct ManifestTables(
    std::sync::Arc<std::sync::Mutex<HashMap<PathBuf, Option<std::sync::Arc<toml::Table>>>>>,
);

impl ManifestTables {
    fn get(&self, dir: &Path) -> Option<std::sync::Arc<toml::Table>> {
        if let Some(known) = self.0.lock().ok().and_then(|map| map.get(dir).cloned()) {
            return known;
        }
        let table = std::fs::read_to_string(dir.join("Cargo.toml"))
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
            .map(std::sync::Arc::new);
        if let Ok(mut map) = self.0.lock() {
            map.insert(dir.to_path_buf(), table.clone());
        }
        table
    }
}

/// The targets of a package that name a path. `None` means that the manifest names a path and
/// yields no target, so it is unreadable and the caller keeps the wide selection.
fn explicit_targets(
    dir: &Path,
    tables: &ManifestTables,
) -> Option<Vec<soll_resolver::cargo_targets::CargoTarget>> {
    // A manifest that does not exist names no target.
    if !dir.join("Cargo.toml").exists() || !names_target_path(tables.get(dir).as_deref()) {
        return Some(Vec::new());
    }
    Some(cargo_targets(dir, &OsFs)).filter(|targets| !targets.is_empty())
}

fn names_target_path(manifest: Option<&toml::Table>) -> bool {
    let Some(manifest) = manifest else {
        return true;
    };
    let has_path = |value: &toml::Value| value.get("path").is_some();
    let build = manifest
        .get("package")
        .and_then(|package| package.get("build"))
        .is_some_and(|build| build.is_str());
    build
        || ["lib", "bin", "test", "bench", "example"]
            .iter()
            .filter_map(|kind| manifest.get(*kind))
            .any(|value| match value.as_array() {
                Some(entries) => entries.iter().any(has_path),
                None => has_path(value),
            })
}

/// Whether a manifest can name a path dependency, directly or from the workspace.
///
/// The test reads the parsed keys, so an escaped key such as `"p\u0061th"` counts. An unreadable
/// manifest says yes. A `path` in another table also says yes, which only widens the selection.
/// A top-level `patch` or `replace` also says yes. The manifest is parsed once.
fn table_names_path_dependency(table: &toml::Table) -> bool {
    fn names(value: &toml::Value) -> bool {
        match value {
            toml::Value::Table(table) => has_key(table),
            toml::Value::Array(items) => items.iter().any(names),
            _ => false,
        }
    }
    fn has_key(table: &toml::Table) -> bool {
        table
            .iter()
            .any(|(key, value)| matches!(key.as_str(), "path" | "workspace") || names(value))
    }
    table.contains_key("patch") || table.contains_key("replace") || has_key(table)
}

/// Whether a `[patch]`, a `[replace]` or a Cargo config can redirect a dependency to a folder.
///
/// A redirected registry dependency is a link edge of a package, so its manifest has no `path`.
fn may_have_overrides(root: &Path, dir: &Path, known: &mut HashMap<PathBuf, bool>) -> bool {
    let mut top_level = |path: PathBuf, keys: &[&str]| {
        *known.entry(path.clone()).or_insert_with(|| {
            // A missing file has no override. A file that cannot be read may have one.
            match std::fs::read_to_string(&path) {
                Ok(text) => text.parse::<toml::Table>().map_or(true, |table| {
                    keys.iter().any(|key| table.contains_key(*key))
                }),
                Err(error) => error.kind() != std::io::ErrorKind::NotFound,
            }
        })
    };
    let folders: Vec<&Path> = dir
        .ancestors()
        .skip(1)
        .take_while(|folder| folder.starts_with(root))
        .collect();
    folders
        .into_iter()
        .any(|folder| top_level(folder.join("Cargo.toml"), &["patch", "replace"]))
        || [".cargo/config.toml", ".cargo/config"]
            .iter()
            .any(|name| top_level(root.join(name), &["patch", "paths", "include"]))
}

fn relative_to(root: &Path, path: &Path) -> Option<String> {
    normalize_path(path)
        .strip_prefix(root)
        .ok()
        .map(|path| path.display().to_string())
}

fn workspace_links(root: &Path) -> WorkspaceLinks {
    let links = cargo_path_dependencies(root, &OsFs);
    let packages = links
        .iter()
        .flat_map(|links| links.keys())
        .filter_map(|dir| relative_to(root, dir))
        .filter(|path| !path.is_empty())
        .collect();
    WorkspaceLinks {
        links,
        packages: std::sync::Arc::new(packages),
    }
}

fn package_links(
    shared: &WorkspaceLinks,
    root: &Path,
    dir: &Path,
    link_check: &LinkCheck,
    tables: &ManifestTables,
) -> CargoPackageLinks {
    let mut closure: Vec<&PathBuf> = Vec::new();
    let mut seen: HashSet<&PathBuf> = HashSet::new();
    let mut pending: Vec<&PathBuf> = shared
        .links
        .as_ref()
        .and_then(|links| links.get(dir))
        .into_iter()
        .flatten()
        .collect();
    while let Some(next) = pending.pop() {
        if !seen.insert(next) {
            continue;
        }
        closure.push(next);
        pending.extend(
            shared
                .links
                .as_ref()
                .and_then(|links| links.get(next))
                .into_iter()
                .flatten(),
        );
    }
    let mut dependencies = Vec::new();
    let mut roots = Vec::new();
    let mut unsafe_root = shared.links.is_none().then_some(UNREADABLE_LINKS);
    for dependency in closure {
        let Some(relative) = relative_to(root, dependency) else {
            continue;
        };
        let Some(targets) = explicit_targets(dependency, tables) else {
            unsafe_root = Some(UNREADABLE_TARGETS);
            continue;
        };
        for target in targets {
            let target_root = normalize_path(&target.root);
            match relative_to(root, &target_root) {
                None => unsafe_root = Some("a Cargo target file is outside the repository"),
                Some(path) if link_check.crosses(&path) => {
                    unsafe_root = Some("a Cargo target file of a dependency crosses a link");
                }
                Some(path) if !target_root.starts_with(dependency) => roots.push(path),
                Some(_) => {}
            }
        }
        dependencies.push(relative);
    }
    roots.sort();
    roots.dedup();
    CargoPackageLinks {
        dependencies,
        roots,
        unsafe_root,
        packages: shared.packages.clone(),
    }
}

fn is_deleted_lock(path: &Path, root: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "Cargo.lock") && !root.join(path).is_file()
}

fn deopts_of_findings(findings: Vec<CargoFinding>, root: &Path) -> Vec<Deopt> {
    let root = normalize_path(root);
    let other_members = || -> Vec<String> {
        let mut prefixes: Vec<String> = cargo_member_dirs(&root, &OsFs)
            .unwrap_or_default()
            .iter()
            .filter_map(|dir| dir.strip_prefix(&root).ok())
            .filter(|relative| !relative.as_os_str().is_empty())
            .map(|relative| relative.display().to_string())
            .collect();
        let excluded = std::fs::read_to_string(root.join("Cargo.toml"))
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
            .and_then(|manifest| {
                manifest
                    .get("workspace")?
                    .get("exclude")?
                    .as_array()
                    .cloned()
            })
            .unwrap_or_default();
        prefixes.extend(
            excluded
                .iter()
                .filter_map(|entry| entry.as_str())
                .map(|entry| entry.trim_matches('/').to_string()),
        );
        prefixes
    };
    let mut deopts = Vec::new();
    for finding in findings {
        let kind = if finding
            .path
            .file_name()
            .is_some_and(|name| name == "Cargo.lock")
        {
            ManifestKind::CargoLock
        } else {
            ManifestKind::CargoToml
        };
        let make = |scope: DeoptScope| Deopt {
            reason: finding.reason.clone(),
            path: finding.path.display().to_string(),
            scope,
            kind,
            precise: false,
        };
        match &finding.selection {
            CargoSelection::All => deopts.push(make(DeoptScope::Workspace)),
            CargoSelection::Dirs(dirs) => {
                for dir in dirs {
                    match dir.strip_prefix(&root) {
                        Ok(relative) if relative.as_os_str().is_empty() => {
                            deopts.push(make(DeoptScope::RootPackage(other_members())));
                        }
                        Ok(relative) => {
                            deopts.push(make(DeoptScope::Package(relative.display().to_string())));
                        }
                        Err(_) => deopts.push(make(DeoptScope::Workspace)),
                    }
                }
            }
        }
    }
    deopts
}

fn widen_to_cargo_dependents(deopts: Vec<Deopt>, root: &Path) -> Vec<Deopt> {
    let root = normalize_path(root);
    let mut widened = Vec::new();
    for deopt in deopts {
        let DeoptScope::Package(prefix) = &deopt.scope else {
            widened.push(deopt);
            continue;
        };
        if !matches!(
            deopt.kind,
            ManifestKind::CargoToml | ManifestKind::BuildScript
        ) {
            widened.push(deopt);
            continue;
        }
        let Some(found) = cargo_dependents(&root, &OsFs, &root.join(prefix)) else {
            widened.push(Deopt {
                reason: "a Cargo dependency cannot be resolved to a package".to_string(),
                scope: DeoptScope::Workspace,
                ..deopt
            });
            continue;
        };
        if found.reaches_override {
            widened.push(Deopt {
                reason: "the change reaches a Cargo override target".to_string(),
                scope: DeoptScope::Workspace,
                ..deopt
            });
            continue;
        }
        let mut dependent_scopes = Vec::new();
        let mut selects_root_package = false;
        for dir in &found.dependents {
            match dir.strip_prefix(&root) {
                Ok(relative) if relative.as_os_str().is_empty() => selects_root_package = true,
                Ok(relative) => dependent_scopes.push(relative.display().to_string()),
                Err(_) => {}
            }
        }
        if selects_root_package {
            widened.push(Deopt {
                reason: "the root package depends on the changed package".to_string(),
                scope: DeoptScope::Workspace,
                ..deopt
            });
            continue;
        }
        for dependent in dependent_scopes {
            widened.push(Deopt {
                reason: format!("depends on the changed package {prefix}"),
                scope: DeoptScope::Package(dependent),
                path: deopt.path.clone(),
                kind: deopt.kind,
                precise: false,
            });
        }
        widened.push(deopt);
    }
    widened
}

/// Reads the text of a root-relative file before the change, like the manifest rule of F-1.
/// Without `--base`, it reads HEAD. When HEAD has the text on disk, the change is committed,
/// so it reads the parent of HEAD. It returns `None` when the parent or the file in the parent
/// cannot be read, for example in a clone with no parent commit, or when the parent has the text on
/// disk too.
pub fn base_text(
    base: Option<&str>,
    root: &Path,
    rel_path: &str,
    errors: &BaseReadErrors,
) -> Option<String> {
    let base_ref = base.unwrap_or("HEAD");
    let base_explicit = base.is_some();
    let candidate = errors.read(base_ref, rel_path);
    if !base_explicit {
        if let Some(ref current) = candidate {
            let disk_path = root.join(rel_path);
            if std::fs::read_to_string(&disk_path).ok().as_ref() == Some(current) {
                return match errors.read_parent_outcome(base_ref, rel_path) {
                    BaseRead::Text(parent) => Some(parent).filter(|parent| parent != current),
                    BaseRead::Absent | BaseRead::RootCommit | BaseRead::Unreadable(_) => None,
                };
            }
        }
    }
    candidate
}

fn added_file_base(base: Option<&str>, root: &Path, rel_path: &str) -> Option<String> {
    let committed = base.is_none()
        && git_show_base("HEAD", rel_path).is_some_and(|head| {
            std::fs::read_to_string(root.join(rel_path)).ok().as_ref() == Some(&head)
        });
    let reference = match (base, committed) {
        (Some(base), _) => base.to_string(),
        (None, true) => "HEAD~1".to_string(),
        (None, false) => "HEAD".to_string(),
    };
    let readable = git_succeeds(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{reference}^{{commit}}"),
    ]);
    let present = git_succeeds(&["cat-file", "-e", &format!("{reference}:{rel_path}")]);
    (readable && !present).then(String::new)
}

fn git_succeeds(args: &[&str]) -> bool {
    process::Command::new("git")
        .args(args)
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Reads the old (base-ref) version of a file from git.
///
/// Uses `git show <base>:<path>` to retrieve the file content at the given
/// base ref. Returns `None` if git fails (e.g., the file is new and has no
/// base version).
pub fn git_show_base(base: &str, rel_path: &str) -> Option<String> {
    let output = process::Command::new("git")
        .args(["show", &format!("{base}:{rel_path}")])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout).ok()
}

fn blob_ids(base: &str, paths: &[PathBuf]) -> HashMap<String, String> {
    let mut ids = HashMap::new();
    for chunk in paths.chunks(2000) {
        let specs = chunk
            .iter()
            .map(|path| format!(":(top,literal){}", path.to_string_lossy()));
        let Ok(output) = process::Command::new("git")
            .args(["ls-tree", "-r", "-z", "--full-name", base, "--"])
            .args(specs)
            .stderr(process::Stdio::null())
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        for entry in output.stdout.split(|byte| *byte == 0) {
            let Ok(entry) = std::str::from_utf8(entry) else {
                continue;
            };
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let mut fields = meta.split(' ');
            if let (Some(_), Some("blob"), Some(id)) = (fields.next(), fields.next(), fields.next())
            {
                ids.insert(path.to_string(), id.to_string());
            }
        }
    }
    ids
}

fn git_show_many(base: &str, paths: &[PathBuf]) -> HashMap<PathBuf, Option<String>> {
    let mut found = HashMap::new();
    let ids = blob_ids(base, paths);
    let Ok(mut child) = process::Command::new("git")
        .args(["cat-file", "--batch"])
        .stdin(process::Stdio::piped())
        .stdout(process::Stdio::piped())
        .stderr(process::Stdio::null())
        .spawn()
    else {
        return found;
    };
    let Some(mut stdin) = child.stdin.take() else {
        return found;
    };
    let requests: String = paths
        .iter()
        .map(|path| match ids.get(path.to_string_lossy().as_ref()) {
            Some(id) => format!("{id}\n"),
            None => format!("{base}:{}\n", path.to_string_lossy()),
        })
        .collect();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(requests.as_bytes());
    });
    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout);
        for path in paths {
            let mut header = String::new();
            if !matches!(reader.read_line(&mut header), Ok(read) if read > 0) {
                break;
            }
            let mut fields = header.split_whitespace().rev();
            let (Some(last), Some(kind)) = (fields.next(), fields.next()) else {
                break;
            };
            if last == "missing" {
                found.insert(path.clone(), None);
                continue;
            }
            let Ok(size) = last.parse::<usize>() else {
                break;
            };
            let mut content = vec![0; size + 1];
            if reader.read_exact(&mut content).is_err() {
                break;
            }
            content.truncate(size);
            let text = (kind == "blob")
                .then(|| String::from_utf8(content).ok())
                .flatten();
            found.insert(path.clone(), text);
        }
    }
    let _ = writer.join();
    let _ = child.wait();
    found
}

#[cfg(test)]
mod tests {
    use super::table_names_path_dependency;

    fn names_path_dependency(text: &str) -> bool {
        text.parse::<toml::Table>()
            .map_or(true, |table| table_names_path_dependency(&table))
    }

    #[test]
    fn a_manifest_with_only_registry_dependencies_names_no_path_dependency() {
        let text =
            "[package]\nname = \"a\"\n[dependencies]\nserde = \"1\"\nb = { version = \"2\" }\n";
        assert!(!names_path_dependency(text));
    }

    #[test]
    fn a_path_or_an_inherited_dependency_is_named() {
        let path = "[dependencies]\nb = { path = \"../b\" }\n";
        let inherited = "[dependencies]\nb.workspace = true\n";
        let unreadable = "[dependencies\n";
        assert!(names_path_dependency(path));
        assert!(names_path_dependency(inherited));
        assert!(names_path_dependency(unreadable));
    }

    #[test]
    fn an_escaped_key_is_named() {
        let path = "[dependencies]\nb = { \"p\\u0061th\" = \"../b\" }\n";
        let inherited = "[dependencies]\nb = { \"\\u0077orkspace\" = true }\n";
        let quoted = "[dependencies.b]\n'path' = \"../b\"\n";
        assert!(names_path_dependency(path));
        assert!(names_path_dependency(inherited));
        assert!(names_path_dependency(quoted));
    }

    #[test]
    fn a_word_in_a_value_is_not_a_key() {
        let text = "[package]\nname = \"a\"\ndescription = \"path workspace\"\n";
        assert!(!names_path_dependency(text));
    }
}
