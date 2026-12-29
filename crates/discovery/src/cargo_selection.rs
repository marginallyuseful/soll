use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

use serde::Deserialize;
use soll_core::{path::normalize_path, vfs::Vfs};
use toml::{Table, Value};

use crate::cargo::{cargo_member_dirs, read_manifest};
use crate::cargo_dependents::{cargo_dependents, override_targets};
use crate::cargo_version_readers::{normalized, version_readers, VersionReaders};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CargoSelection {
    All,
    Dirs(BTreeSet<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoFinding {
    pub path: PathBuf,
    pub rule: u8,
    pub reason: String,
    pub selection: CargoSelection,
}

pub fn is_cargo_dependency_file(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("Cargo.toml" | "Cargo.lock")
    )
}

pub fn cargo_findings(
    root: &Path,
    vfs: &dyn Vfs,
    changed: &[PathBuf],
    read_base: &dyn Fn(&Path) -> Option<String>,
) -> Vec<CargoFinding> {
    let cached = ManifestCache {
        inner: vfs,
        texts: Mutex::default(),
    };
    let context = Context {
        root: normalize_path(root),
        vfs: &cached,
        changed: changed.iter().cloned().collect(),
        read_base,
        heads: RefCell::default(),
        bases: RefCell::default(),
        workspace_roots: RefCell::default(),
    };
    let mut by_workspace: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for path in changed.iter().filter(|path| is_cargo_dependency_file(path)) {
        by_workspace
            .entry(context.governing_workspace(path))
            .or_default()
            .push(path.clone());
    }
    let mut findings = Vec::new();
    for (workspace, paths) in by_workspace {
        analyze_workspace(&context, &workspace, &paths, &mut findings);
    }
    findings
}

struct ManifestCache<'a> {
    inner: &'a dyn Vfs,
    texts: Mutex<HashMap<PathBuf, Result<String, io::ErrorKind>>>,
}

impl Vfs for ManifestCache<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if !path.ends_with("Cargo.toml") {
            return self.inner.read_to_string(path);
        }
        let mut texts = self.texts.lock().unwrap_or_else(|error| error.into_inner());
        let text = texts.entry(path.to_path_buf()).or_insert_with(|| {
            self.inner
                .read_to_string(path)
                .map_err(|error| error.kind())
        });
        text.clone().map_err(io::Error::from)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

struct Context<'a> {
    root: PathBuf,
    vfs: &'a dyn Vfs,
    changed: BTreeSet<PathBuf>,
    read_base: &'a dyn Fn(&Path) -> Option<String>,
    heads: RefCell<HashMap<PathBuf, Option<String>>>,
    bases: RefCell<HashMap<PathBuf, Option<String>>>,
    workspace_roots: RefCell<HashMap<PathBuf, bool>>,
}

impl Context<'_> {
    fn head(&self, relative: &Path) -> Option<String> {
        if let Some(text) = self.heads.borrow().get(relative) {
            return text.clone();
        }
        let text = self.vfs.read_to_string(&self.root.join(relative)).ok();
        self.heads
            .borrow_mut()
            .insert(relative.to_path_buf(), text.clone());
        text
    }

    fn base(&self, relative: &Path) -> Option<String> {
        if !self.changed.contains(relative) {
            return self.head(relative);
        }
        if let Some(text) = self.bases.borrow().get(relative) {
            return text.clone();
        }
        let text = (self.read_base)(relative);
        self.bases
            .borrow_mut()
            .insert(relative.to_path_buf(), text.clone());
        text
    }

    fn governing_workspace(&self, path: &Path) -> PathBuf {
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        if path.file_name().is_some_and(|name| name == "Cargo.lock") {
            return dir;
        }
        for ancestor in dir.ancestors() {
            let known = self.workspace_roots.borrow().get(ancestor).copied();
            let has_workspace = known.unwrap_or_else(|| {
                let manifest = ancestor.join("Cargo.toml");
                let text = self.head(&manifest).or_else(|| self.base(&manifest));
                // An ancestor that does not parse may hold the workspace: assume it does.
                let own = path.file_name().is_some_and(|name| name == "Cargo.toml")
                    && ancestor == dir.as_path();
                let found = text.is_some_and(|text| match text.parse::<Table>() {
                    Ok(table) => table.contains_key("workspace"),
                    Err(_) => !own,
                });
                self.workspace_roots
                    .borrow_mut()
                    .insert(ancestor.to_path_buf(), found);
                found
            });
            if has_workspace {
                return ancestor.to_path_buf();
            }
        }
        dir
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Base,
    Head,
}

struct Node {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    key: String,
    dir: Option<PathBuf>,
    deps: BTreeSet<usize>,
}

struct Package {
    name: String,
    version: String,
    dir: PathBuf,
    manifest: Table,
}

struct Shape {
    nodes: Vec<Node>,
    reverse: Vec<Vec<usize>>,
    by_name: HashMap<String, Vec<usize>>,
}

#[derive(Deserialize)]
struct LockFile {
    #[serde(default)]
    package: Vec<LockEntry>,
}

#[derive(Deserialize)]
struct LockEntry {
    name: Option<String>,
    version: Option<String>,
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}

fn plain_string(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains(['"', '\\'])).then(|| inner.to_string())
}

fn plain_lock_entries(text: &str) -> Option<Vec<LockEntry>> {
    let mut packages: Vec<LockEntry> = Vec::new();
    let mut in_dependencies = false;
    for line in text.lines() {
        if in_dependencies {
            if line == "]" {
                in_dependencies = false;
            } else {
                let item = line.strip_prefix(' ')?;
                let item = item.strip_suffix(',').unwrap_or(item);
                packages.last_mut()?.dependencies.push(plain_string(item)?);
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            packages.push(LockEntry {
                name: None,
                version: None,
                source: None,
                checksum: None,
                dependencies: Vec::new(),
            });
            continue;
        }
        let (key, value) = line.split_once(" = ")?;
        let Some(package) = packages.last_mut() else {
            if key == "version" && value.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            return None;
        };
        let slot = match key {
            "name" => &mut package.name,
            "version" => &mut package.version,
            "source" => &mut package.source,
            "checksum" => &mut package.checksum,
            "dependencies" => match value {
                "[" => {
                    in_dependencies = true;
                    continue;
                }
                _ => {
                    let list = value.strip_prefix('[')?.strip_suffix(']')?;
                    for item in list.split(", ").filter(|item| !item.is_empty()) {
                        package.dependencies.push(plain_string(item)?);
                    }
                    continue;
                }
            },
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(plain_string(value)?);
    }
    (!in_dependencies).then_some(packages)
}

struct Graph {
    shape: Rc<Shape>,
    from_lock: bool,
    dev_only: HashSet<(usize, usize)>,
}

impl Deref for Graph {
    type Target = Shape;

    fn deref(&self) -> &Shape {
        &self.shape
    }
}

struct Reach {
    selected: BTreeSet<usize>,
    spreading: BTreeSet<usize>,
}

impl Graph {
    fn finish(nodes: Vec<Node>, from_lock: bool) -> Graph {
        let mut reverse = vec![Vec::new(); nodes.len()];
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, node) in nodes.iter().enumerate() {
            by_name.entry(node.name.clone()).or_default().push(index);
            for dep in &node.deps {
                reverse[*dep].push(index);
            }
        }
        Graph {
            shape: Rc::new(Shape {
                nodes,
                reverse,
                by_name,
            }),
            from_lock,
            dev_only: HashSet::new(),
        }
    }

    fn shared(&self) -> Graph {
        Graph {
            shape: Rc::clone(&self.shape),
            from_lock: self.from_lock,
            dev_only: HashSet::new(),
        }
    }

    fn from_lock(text: &str) -> Result<Graph, String> {
        let packages = match plain_lock_entries(text) {
            Some(packages) => packages,
            None => {
                let file: LockFile = toml::from_str(text)
                    .map_err(|error| format!("Cargo.lock does not parse: {error}"))?;
                file.package
            }
        };
        let mut entries = Vec::with_capacity(packages.len());
        let mut path_names: HashMap<String, usize> = HashMap::new();
        for package in packages {
            let (Some(name), Some(version)) = (package.name, package.version) else {
                return Err("Cargo.lock has an entry without a name or a version".to_string());
            };
            if package.source.is_none() {
                *path_names.entry(name.clone()).or_default() += 1;
            }
            entries.push((
                name,
                version,
                package.source,
                package.checksum,
                package.dependencies,
            ));
        }
        let mut nodes = Vec::with_capacity(entries.len());
        let mut raw_dependencies = Vec::with_capacity(entries.len());
        for (name, version, source, checksum, dependencies) in entries {
            let key = match &source {
                Some(source) => format!("{name} {version} {source}"),
                None if path_names[&name] > 1 => format!("{name} {version}"),
                None => name.clone(),
            };
            nodes.push(Node {
                name,
                version,
                source,
                checksum,
                key,
                dir: None,
                deps: BTreeSet::new(),
            });
            raw_dependencies.push(dependencies);
        }
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, node) in nodes.iter().enumerate() {
            by_name.entry(&node.name).or_default().push(index);
        }
        let mut resolved: Vec<BTreeSet<usize>> = Vec::new();
        for (position, dependencies) in raw_dependencies.iter().enumerate() {
            let name = &nodes[position].name;
            let mut deps = BTreeSet::new();
            for dependency in dependencies {
                let mut parts = dependency.split_whitespace();
                let target = parts.next().unwrap_or_default();
                let version = parts.next();
                let source = parts
                    .next()
                    .map(|source| source.trim_matches(|c| c == '(' || c == ')'));
                let candidates: Vec<usize> =
                    by_name
                        .get(target)
                        .map(|found| {
                            found
                                .iter()
                                .copied()
                                .filter(|&index| {
                                    version.is_none_or(|version| nodes[index].version == version)
                                        && source.is_none_or(|source| {
                                            nodes[index].source.as_deref().map(|found| {
                                                found.split('#').next().unwrap_or(found)
                                            }) == Some(source)
                                        })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                let candidates = if source.is_none() && candidates.len() > 1 {
                    candidates
                        .into_iter()
                        .filter(|&index| nodes[index].source.is_none())
                        .collect()
                } else {
                    candidates
                };
                match candidates.as_slice() {
                    [only] => {
                        deps.insert(*only);
                    }
                    _ => {
                        return Err(format!(
                            "Cargo.lock dependency {dependency} of {name} does not resolve to one entry"
                        ))
                    }
                }
            }
            resolved.push(deps);
        }
        for (node, deps) in nodes.iter_mut().zip(resolved) {
            node.deps = deps;
        }
        Ok(Graph::finish(nodes, true))
    }

    fn from_manifests(packages: &[Package], workspace_dependencies: &Table) -> Graph {
        let mut nodes: Vec<Node> = packages
            .iter()
            .map(|package| Node {
                name: package.name.clone(),
                version: package.version.clone(),
                source: None,
                checksum: None,
                key: package.name.clone(),
                dir: Some(package.dir.clone()),
                deps: BTreeSet::new(),
            })
            .collect();
        let mut index_of: HashMap<String, usize> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.name.clone(), index))
            .collect();
        for (position, package) in packages.iter().enumerate() {
            for name in declared_dependency_names(&package.manifest, workspace_dependencies) {
                let target = *index_of.entry(name.clone()).or_insert_with(|| {
                    nodes.push(Node {
                        name: name.clone(),
                        version: String::new(),
                        source: Some("manifest".to_string()),
                        checksum: None,
                        key: format!("{name} - manifest"),
                        dir: None,
                        deps: BTreeSet::new(),
                    });
                    nodes.len() - 1
                });
                nodes[position].deps.insert(target);
            }
        }
        Graph::finish(nodes, false)
    }

    fn named(&self, name: &str) -> &[usize] {
        self.by_name.get(name).map_or(&[], Vec::as_slice)
    }

    fn key_index(&self) -> Option<HashMap<&str, usize>> {
        let mut found = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if found.insert(node.key.as_str(), index).is_some() {
                return None;
            }
        }
        Some(found)
    }

    fn fingerprint(&self, index: usize, member: bool) -> u64 {
        let node = &self.nodes[index];
        let mut deps: Vec<&str> = node
            .deps
            .iter()
            .map(|&dep| self.nodes[dep].key.as_str())
            .collect();
        deps.sort_unstable();
        let mut hasher = DefaultHasher::new();
        if !member {
            node.version.hash(&mut hasher);
        }
        node.source.hash(&mut hasher);
        node.checksum.hash(&mut hasher);
        deps.hash(&mut hasher);
        hasher.finish()
    }

    fn below(&self, starts: &[usize]) -> BTreeSet<usize> {
        let mut seen: BTreeSet<usize> = starts.iter().copied().collect();
        let mut frontier: Vec<usize> = starts.to_vec();
        while let Some(index) = frontier.pop() {
            for &child in &self.nodes[index].deps {
                if seen.insert(child) {
                    frontier.push(child);
                }
            }
        }
        seen
    }

    fn reach(&self, starts: &[usize], local: &[usize]) -> Reach {
        let mut spreading: BTreeSet<usize> = starts.iter().copied().collect();
        let mut selected: BTreeSet<usize> = spreading.clone();
        selected.extend(local.iter().copied());
        let mut frontier: Vec<usize> = starts.to_vec();
        while let Some(index) = frontier.pop() {
            for &parent in &self.reverse[index] {
                selected.insert(parent);
                if self.dev_only.contains(&(parent, index)) {
                    continue;
                }
                if spreading.insert(parent) {
                    frontier.push(parent);
                }
            }
        }
        Reach {
            selected,
            spreading,
        }
    }

    fn member_dirs(
        &self,
        reached: &BTreeSet<usize>,
        dirs: &HashMap<String, PathBuf>,
    ) -> BTreeSet<PathBuf> {
        reached
            .iter()
            .map(|&index| &self.nodes[index])
            .filter(|node| node.source.is_none())
            .filter_map(|node| dirs.get(&node.name).cloned())
            .collect()
    }
}

fn dependency_tables(manifest: &Table) -> Vec<(String, &Table)> {
    let mut tables = Vec::new();
    for key in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "dev_dependencies",
        "build_dependencies",
    ] {
        if let Some(table) = manifest.get(key).and_then(Value::as_table) {
            tables.push((key.replace('_', "-"), table));
        }
    }
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        for (cfg, target) in targets {
            let Some(target) = target.as_table() else {
                continue;
            };
            for key in [
                "dependencies",
                "dev-dependencies",
                "build-dependencies",
                "dev_dependencies",
                "build_dependencies",
            ] {
                if let Some(table) = target.get(key).and_then(Value::as_table) {
                    tables.push((format!("target.{cfg}.{}", key.replace('_', "-")), table));
                }
            }
        }
    }
    tables
}

fn dependency_name_ref<'a>(
    key: &'a str,
    value: &'a Value,
    workspace_dependencies: &'a Table,
) -> &'a str {
    let renamed = |value: &'a Value| value.get("package").and_then(Value::as_str);
    if let Some(name) = renamed(value) {
        return name;
    }
    let inherits = value.get("workspace").and_then(Value::as_bool) == Some(true);
    if inherits {
        if let Some(name) = workspace_dependencies.get(key).and_then(renamed) {
            return name;
        }
    }
    key
}

fn dependency_name(key: &str, value: &Value, workspace_dependencies: &Table) -> String {
    dependency_name_ref(key, value, workspace_dependencies).to_string()
}

fn declared_dependency_names(manifest: &Table, workspace_dependencies: &Table) -> BTreeSet<String> {
    dependency_tables(manifest)
        .into_iter()
        .flat_map(|(_, table)| table.iter())
        .map(|(key, value)| dependency_name(key, value, workspace_dependencies))
        .collect()
}

fn unresolved_inheritance(manifest: &Table, workspace_dependencies: &Table) -> Option<String> {
    dependency_tables(manifest)
        .into_iter()
        .flat_map(|(_, table)| table.iter())
        .find(|(key, value)| {
            value.get("workspace").and_then(Value::as_bool) == Some(true)
                && !workspace_dependencies.contains_key(key.as_str())
        })
        .map(|(key, _)| key.clone())
}

fn declared_paths(manifest: &Table, workspace_dependencies: &Table) -> Vec<(bool, String)> {
    dependency_tables(manifest)
        .into_iter()
        .flat_map(|(_, table)| table.iter())
        .filter_map(|(key, value)| {
            let inherited = value.get("workspace").and_then(Value::as_bool) == Some(true);
            let source = if inherited {
                workspace_dependencies.get(key)?
            } else {
                value
            };
            let path = source.get("path")?.as_str()?;
            Some((inherited, path.to_string()))
        })
        .collect()
}

struct Declared<'a> {
    value: &'a Value,
    name: String,
}

fn declare<'a>(key: &str, value: &'a Value, workspace_dependencies: &Table) -> Declared<'a> {
    Declared {
        value,
        name: dependency_name(key, value, workspace_dependencies),
    }
}

fn declarations<'a>(
    manifest: &'a Table,
    workspace_dependencies: &Table,
) -> BTreeMap<String, Declared<'a>> {
    let mut found = BTreeMap::new();
    for (table_name, table) in dependency_tables(manifest) {
        for (key, value) in table {
            found.insert(
                format!("{table_name}.{key}"),
                declare(key, value, workspace_dependencies),
            );
        }
    }
    found
}

fn entry_dependency_names(entries: &[&Value]) -> BTreeSet<String> {
    entries
        .iter()
        .filter_map(|entry| entry.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|entry| {
            if let Some(name) = entry.strip_prefix("dep:") {
                return Some(name.to_string());
            }
            entry
                .split_once('/')
                .map(|(name, _)| name.trim_end_matches('?').to_string())
        })
        .collect()
}

#[derive(Default)]
struct Starts {
    dependencies: BTreeSet<String>,
    forwarding: BTreeSet<String>,
    declaring: BTreeSet<String>,
    local: BTreeSet<String>,
    declarations_changed: bool,
    declaration_seen: bool,
    spreading_declaration: bool,
    members: BTreeSet<String>,
    versioned: BTreeSet<String>,
    requirement_versioned: bool,
    declaration_skipped: bool,
    patched: BTreeSet<String>,
    own_dirs: BTreeSet<PathBuf>,
    all: Vec<String>,
}

fn sub_table(table: &Table, key: &str) -> Table {
    table
        .get(key)
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default()
}

fn changed_keys<'a>(base: &'a Table, head: &'a Table) -> Vec<&'a String> {
    let mut keys: BTreeSet<&String> = base.keys().chain(head.keys()).collect();
    keys.retain(|key| base.get(*key) != head.get(*key));
    keys.into_iter().collect()
}

const TOOL_LINTS: [&str; 2] = ["clippy", "rustdoc"];

fn only_tool_lints(base: &Table, head: &Table) -> bool {
    changed_keys(base, head)
        .into_iter()
        .all(|key| TOOL_LINTS.contains(&key.as_str()))
}

struct Declarations<'a> {
    base_workspace_dependencies: &'a Table,
    head_workspace_dependencies: &'a Table,
    workspace: &'a Workspace<'a>,
}

impl Declarations<'_> {
    fn no_effect(&self, name: &str) -> bool {
        self.workspace.no_effect(name)
    }
}

const SOURCE_KEYS: [&str; 7] = ["path", "git", "branch", "tag", "rev", "registry", "package"];

fn feature_view(value: &Value) -> Vec<Option<&Value>> {
    let table = value.as_table();
    ["features", "default-features", "default_features"]
        .into_iter()
        .chain(SOURCE_KEYS)
        .map(|key| table?.get(key))
        .collect()
}

fn feature_declaration_changed(old: Option<&Value>, new: Option<&Value>) -> bool {
    match (old, new) {
        (Some(old), Some(new)) => feature_view(old) != feature_view(new),
        _ => true,
    }
}

fn is_dev_declaration(key: &str) -> bool {
    key.starts_with("dev-dependencies.") || key.contains(".dev-dependencies.")
}

fn dev_only_names(manifest: &Table, workspace_dependencies: &Table) -> BTreeSet<String> {
    let is_dev = |name: &str| name == "dev-dependencies" || name.ends_with(".dev-dependencies");
    let tables = dependency_tables(manifest);
    let names = |dev: bool| -> BTreeSet<String> {
        tables
            .iter()
            .filter(|(table_name, _)| is_dev(table_name) == dev)
            .flat_map(|(_, table)| table.iter())
            .map(|(key, value)| dependency_name(key, value, workspace_dependencies))
            .collect()
    };
    let dev = names(true);
    if dev.is_empty() {
        return dev;
    }
    dev.difference(&names(false)).cloned().collect()
}

fn diff_dependency_declarations(
    base: &Table,
    head: &Table,
    declarations_context: &Declarations,
    starts: &mut Starts,
) {
    let before = declarations(base, declarations_context.base_workspace_dependencies);
    let after = declarations(head, declarations_context.head_workspace_dependencies);
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for key in keys {
        let (old, new) = (before.get(key), after.get(key));
        if old.map(|declared| &declared.value) == new.map(|declared| &declared.value) {
            continue;
        }
        if let (Some(old), Some(new)) = (old, new) {
            if only_version_differs(old.value, new.value) {
                starts.requirement_versioned = true;
                starts.declaration_skipped = true;
                continue;
            }
            if only_requirement_differs(old.value, new.value)
                && declarations_context.no_effect(&new.name)
            {
                starts.declaration_skipped = true;
                continue;
            }
        }
        starts.declaration_seen = true;
        starts.spreading_declaration |= !is_dev_declaration(key);
        let forwarding = feature_declaration_changed(
            old.map(|declared| declared.value),
            new.map(|declared| declared.value),
        );
        for declared in old.into_iter().chain(new) {
            starts.dependencies.insert(declared.name.clone());
            if forwarding {
                starts.forwarding.insert(declared.name.clone());
            }
        }
    }
}

fn diff_workspace_dependencies(
    base: &Table,
    head: &Table,
    view: &WorkspaceView,
    declarations: &Declarations,
    starts: &mut Starts,
) {
    let inherited = view.inherited_keys();
    for key in changed_keys(base, head) {
        if !inherited.contains(key.as_str()) {
            continue;
        }
        if let (Some(old), Some(new)) = (base.get(key), head.get(key)) {
            if only_version_differs(old, new) {
                starts.versioned.extend(view.inheriting_dependents(key));
                continue;
            }
        }
        if let (Some(old), Some(new)) = (base.get(key), head.get(key)) {
            if only_requirement_differs(old, new)
                && declarations.no_effect(&dependency_name(key, new, &Table::new()))
            {
                continue;
            }
        }
        let forwarding = feature_declaration_changed(base.get(key), head.get(key));
        let names = [base, head]
            .into_iter()
            .filter_map(|table| table.get(key))
            .map(|value| dependency_name(key, value, &Table::new()))
            .chain(std::iter::once(key.clone()));
        for name in names {
            if forwarding {
                starts.forwarding.insert(name.clone());
            }
            starts.dependencies.insert(name);
        }
    }
}

fn diff_patches(base: &Table, head: &Table, starts: &mut Starts) {
    for key in ["patch", "replace"] {
        let (before, after) = (sub_table(base, key), sub_table(head, key));
        for entry in changed_keys(&before, &after) {
            if key == "patch" {
                let (old, new) = (sub_table(&before, entry), sub_table(&after, entry));
                for name in changed_keys(&old, &new) {
                    starts.patched.insert(name.clone());
                }
            } else {
                let name = entry.rsplit(['/', '#']).next().unwrap_or(entry);
                let name = name.split(':').next().unwrap_or(name);
                starts.patched.insert(name.to_string());
            }
        }
    }
}

fn chained_entries<'a>(tables: &[&'a Table], key: &str) -> Vec<&'a Value> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pending = vec![key.to_string()];
    let mut entries = Vec::new();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        for value in tables.iter().filter_map(|table| table.get(&name)) {
            entries.push(value);
            pending.extend(
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string),
            );
        }
    }
    entries
}

fn diff_features(base: &Table, head: &Table, member: &str, starts: &mut Starts) {
    let (before, after) = (sub_table(base, "features"), sub_table(head, "features"));
    starts.members.insert(member.to_string());
    let declared: BTreeMap<&str, &str> = [base, head]
        .into_iter()
        .flat_map(dependency_tables)
        .flat_map(|(_, table)| table.iter())
        .map(|(key, value)| {
            let name = value.get("package").and_then(Value::as_str).unwrap_or(key);
            (key.as_str(), name)
        })
        .collect();
    for key in changed_keys(&before, &after) {
        let entries = chained_entries(&[&before, &after], key);
        let mut names = entry_dependency_names(&entries);
        names.extend(
            entries
                .iter()
                .filter_map(|entry| entry.as_array())
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|entry| declared.get(entry))
                .map(|name| name.to_string()),
        );
        starts.forwarding.extend(names.iter().cloned());
        starts.dependencies.extend(names);
    }
}

struct WorkspaceView<'a> {
    workspace: &'a Workspace<'a>,
    manifest_dir: PathBuf,
    ctx: &'a Context<'a>,
}

impl WorkspaceView<'_> {
    fn member_dir(&self, entry: &str) -> PathBuf {
        normalize_path(&self.ctx.root.join(&self.manifest_dir).join(entry))
    }

    fn member_manifest(&self, entry: &str, added: bool) -> Option<Table> {
        let path = self.manifest_dir.join(entry).join("Cargo.toml");
        let text = if added {
            self.ctx.head(&path)
        } else {
            self.ctx.base(&path)
        };
        text?.parse::<Table>().ok()
    }

    fn inherited_keys(&self) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for side in [Side::Head, Side::Base] {
            for manifest in self.workspace.manifests(side) {
                for (_, table) in dependency_tables(manifest) {
                    keys.extend(
                        table
                            .iter()
                            .filter(|(_, value)| {
                                value.get("workspace").and_then(Value::as_bool) == Some(true)
                            })
                            .map(|(key, _)| key.clone()),
                    );
                }
            }
        }
        keys
    }

    fn inheriting_dependents(&self, key: &str) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for manifest in self.workspace.manifests(Side::Head) {
            let inherits = dependency_tables(manifest).into_iter().any(|(_, table)| {
                table
                    .get(key)
                    .and_then(|value| value.get("workspace")?.as_bool())
                    == Some(true)
            });
            if inherits {
                names.extend(package_name(manifest));
            }
        }
        names
    }

    fn inheriting_members(&self, key: &str) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for manifest in self.workspace.manifests(Side::Head) {
            let package = sub_table(manifest, "package");
            let inherits = package
                .get(key)
                .and_then(|value| value.get("workspace"))
                .and_then(Value::as_bool)
                == Some(true);
            if inherits {
                if let Some(name) = package.get("name").and_then(Value::as_str) {
                    names.insert(name.to_string());
                }
            }
        }
        names
    }
}

struct BaseVfs<'a> {
    head: &'a dyn Vfs,
    changed: HashMap<PathBuf, Option<String>>,
}

impl BaseVfs<'_> {
    fn children_of(&self, dir: &Path) -> BTreeSet<PathBuf> {
        self.changed
            .iter()
            .filter(|(_, text)| text.is_some())
            .filter_map(|(path, _)| {
                let below = path.strip_prefix(dir).ok()?;
                let first = below.components().next()?;
                Some(dir.join(first))
            })
            .collect()
    }
}

impl Vfs for BaseVfs<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        match self.changed.get(path) {
            Some(Some(text)) => Ok(text.clone()),
            Some(None) => Err(io::ErrorKind::NotFound.into()),
            None => self.head.read_to_string(path),
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_to_string(path).map(String::into_bytes)
    }

    fn is_file(&self, path: &Path) -> bool {
        match self.changed.get(path) {
            Some(text) => text.is_some(),
            None => self.head.is_file(path),
        }
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.head.is_dir(path) || !self.children_of(path).is_empty()
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let listed = self.head.read_dir(dir);
        let mut entries: BTreeSet<PathBuf> = self.children_of(dir);
        match listed {
            Ok(found) => entries.extend(found),
            Err(error) if entries.is_empty() => return Err(error),
            Err(_) => {}
        }
        Ok(entries.into_iter().collect())
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        match self.changed.get(path) {
            Some(Some(text)) => Ok(text.len() as u64),
            Some(None) => Err(io::ErrorKind::NotFound.into()),
            None => self.head.file_size(path),
        }
    }
}

const PACKAGE_KEYS_OUTSIDE_THE_BUILD: [&str; 6] = [
    "metadata",
    "documentation",
    "keywords",
    "categories",
    "exclude",
    "include",
];

const DOCUMENTATION_TARGET_KEYS: [&str; 2] = ["doc", "doc-scrape-examples"];

fn package_without_metadata(package: &Table) -> Table {
    let mut package = package.clone();
    for key in PACKAGE_KEYS_OUTSIDE_THE_BUILD {
        package.remove(key);
    }
    package
}

fn target_without_documentation_keys(value: Option<&Value>) -> Option<Value> {
    let strip = |table: &Table| -> Table {
        table
            .iter()
            .filter(|(key, _)| !DOCUMENTATION_TARGET_KEYS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    match value? {
        Value::Table(table) => Some(strip(table))
            .filter(|table| !table.is_empty())
            .map(Value::Table),
        Value::Array(items) => Some(Value::Array(
            items
                .iter()
                .map(|item| match item {
                    Value::Table(table) => Value::Table(strip(table)),
                    other => other.clone(),
                })
                .collect(),
        )),
        other => Some(other.clone()),
    }
}

fn effective_package(manifest: &Table) -> Table {
    let inherited = sub_table(&sub_table(manifest, "workspace"), "package");
    let mut package = sub_table(manifest, "package");
    for (key, value) in package.iter_mut() {
        let inherits = value.get("workspace").and_then(Value::as_bool) == Some(true);
        if let (true, Some(found)) = (inherits, inherited.get(key)) {
            *value = found.clone();
        }
    }
    package
}

fn package_name(manifest: &Table) -> Option<String> {
    manifest
        .get("package")?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

fn without_version(package: &Table) -> Table {
    let mut package = package.clone();
    package.remove("version");
    package
}

fn record_package_change(
    starts: &mut Starts,
    before: &Table,
    after: &Table,
    names: [Option<String>; 2],
) {
    let (before, after) = (
        package_without_metadata(before),
        package_without_metadata(after),
    );
    if before == after {
        return;
    }
    let target = if without_version(&before) == without_version(&after) {
        &mut starts.versioned
    } else {
        &mut starts.members
    };
    target.extend(names.into_iter().flatten());
}

fn same_without_version(old: &Table, new: &Table) -> bool {
    let others = |table: &Table| table.keys().filter(|key| *key != "version").count();
    others(old) == others(new)
        && old
            .iter()
            .filter(|(key, _)| *key != "version")
            .all(|(key, value)| new.get(key) == Some(value))
}

fn only_version_differs(old: &Value, new: &Value) -> bool {
    let (Some(old), Some(new)) = (old.as_table(), new.as_table()) else {
        return false;
    };
    let has_path = |table: &Table| table.get("path").is_some_and(Value::is_str);
    has_path(old) && has_path(new) && same_without_version(old, new)
}

fn only_requirement_differs(old: &Value, new: &Value) -> bool {
    let registry = |table: &Table| {
        table.contains_key("version") && !table.contains_key("path") && !table.contains_key("git")
    };
    match (old, new) {
        (Value::String(_), Value::String(_)) => true,
        (Value::String(_), Value::Table(table)) | (Value::Table(table), Value::String(_)) => {
            registry(table) && table.keys().all(|key| key == "version")
        }
        (Value::Table(old), Value::Table(new)) => {
            registry(old) && registry(new) && same_without_version(old, new)
        }
        _ => false,
    }
}

fn diff_manifest(
    base: &Table,
    head: &Table,
    view: &WorkspaceView,
    declarations_context: &Declarations,
    starts: &mut Starts,
) {
    let member = package_name(head).or_else(|| package_name(base));
    for key in changed_keys(base, head) {
        match key.as_str() {
            "package" if base.contains_key("workspace") || head.contains_key("workspace") => {
                let (before, after) = (effective_package(base), effective_package(head));
                let resolver_may_change = changed_keys(&before, &after)
                    .into_iter()
                    .any(|field| field == "edition" || field == "resolver");
                let explicit = |manifest: &Table| {
                    sub_table(manifest, "workspace").contains_key("resolver")
                        && !changed_keys(&before, &after)
                            .into_iter()
                            .any(|field| field == "resolver")
                };
                if resolver_may_change && !(explicit(base) && explicit(head)) {
                    starts.all.push(
                        "the edition or the resolver of the root package can change the workspace resolver"
                            .to_string(),
                    );
                }
                record_package_change(
                    starts,
                    &before,
                    &after,
                    [member.clone(), package_name(base)],
                );
            }
            "package" => {
                let (before, after) = (sub_table(base, "package"), sub_table(head, "package"));
                record_package_change(
                    starts,
                    &before,
                    &after,
                    [member.clone(), package_name(base)],
                );
            }
            "lib" | "bin" | "test" | "bench" | "example" => {
                let (before, after) = (
                    target_without_documentation_keys(base.get(key.as_str())),
                    target_without_documentation_keys(head.get(key.as_str())),
                );
                if before != after {
                    starts.members.extend(member.clone());
                    starts.members.extend(package_name(base));
                }
            }
            "lints" => {
                let (before, after) = (sub_table(base, "lints"), sub_table(head, "lints"));
                if !only_tool_lints(&before, &after) {
                    starts.members.extend(member.clone());
                }
            }
            "features" => {
                if let Some(member) = &member {
                    diff_features(base, head, member, starts);
                }
            }
            "dependencies" | "dev-dependencies" | "build-dependencies" | "dev_dependencies"
            | "build_dependencies" | "target" => {
                diff_dependency_declarations(base, head, declarations_context, starts);
                starts.declarations_changed |=
                    starts.declaration_seen || !starts.declaration_skipped;
            }
            "patch" | "replace" => diff_patches(base, head, starts),
            "badges" => {}
            "workspace" => diff_workspace(
                &sub_table(base, "workspace"),
                &sub_table(head, "workspace"),
                view,
                declarations_context,
                starts,
            ),
            "profile" => starts.all.push("a profile changed".to_string()),
            other => starts.all.push(format!("the table {other} changed")),
        }
    }
    if starts.requirement_versioned {
        starts.versioned.extend(member.clone());
    }
    if starts.declarations_changed {
        let spreading = starts.spreading_declaration || !starts.declaration_seen;
        let target = if spreading {
            &mut starts.declaring
        } else {
            &mut starts.local
        };
        target.extend(member.clone());
    }
}

fn diff_workspace(
    base: &Table,
    head: &Table,
    view: &WorkspaceView,
    declarations: &Declarations,
    starts: &mut Starts,
) {
    for key in changed_keys(base, head) {
        match key.as_str() {
            "dependencies" => diff_workspace_dependencies(
                &sub_table(base, "dependencies"),
                &sub_table(head, "dependencies"),
                view,
                declarations,
                starts,
            ),
            "package" => {
                let (before, after) = (sub_table(base, "package"), sub_table(head, "package"));
                for field in changed_keys(&before, &after)
                    .into_iter()
                    .filter(|field| !PACKAGE_KEYS_OUTSIDE_THE_BUILD.contains(&field.as_str()))
                {
                    let target = if field == "version" {
                        &mut starts.versioned
                    } else {
                        &mut starts.members
                    };
                    target.extend(view.inheriting_members(field));
                }
            }
            "lints" => {
                let (before, after) = (sub_table(base, "lints"), sub_table(head, "lints"));
                if !only_tool_lints(&before, &after) {
                    starts
                        .all
                        .push("a workspace lint of a build tool changed".to_string());
                }
            }
            "members" => diff_members(base, head, view, declarations, starts),
            other => starts
                .all
                .push(format!("the workspace key {other} changed")),
        }
    }
}

fn member_entries(table: &Table) -> Vec<String> {
    table
        .get("members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn diff_members(
    base: &Table,
    head: &Table,
    view: &WorkspaceView,
    declarations: &Declarations,
    starts: &mut Starts,
) {
    let (before, after) = (member_entries(base), member_entries(head));
    let changed: Vec<&String> = before
        .iter()
        .filter(|entry| !after.contains(entry))
        .chain(after.iter().filter(|entry| !before.contains(entry)))
        .collect();
    let unchanged_set = changed.is_empty();
    let pattern = changed.iter().any(|entry| entry.contains(['*', '?', '[']));
    if unchanged_set || pattern {
        starts
            .all
            .push("the workspace key members changed".to_string());
        return;
    }
    for entry in changed {
        let added = !before.contains(entry);
        let manifest = view.member_manifest(entry, added);
        match manifest.as_ref().and_then(package_name) {
            Some(name) => {
                starts.members.insert(name.clone());
                if let Some(manifest) = &manifest {
                    let empty = Table::new();
                    let (old, new) = if added {
                        (&empty, manifest)
                    } else {
                        (manifest, &empty)
                    };
                    diff_dependency_declarations(old, new, declarations, starts);
                    diff_features(old, new, &name, starts);
                }
                if added {
                    starts.own_dirs.insert(view.member_dir(entry));
                }
            }
            None => starts
                .all
                .push(format!("the manifest of the member {entry} cannot be read")),
        }
    }
}

struct WorkspaceGraphs {
    base: Graph,
    head: Graph,
}

struct Stability {
    affected: BTreeSet<String>,
}

fn hash_value(value: &Value, hasher: &mut DefaultHasher) {
    match value {
        Value::String(text) => (0u8, text).hash(hasher),
        Value::Integer(number) => (1u8, number).hash(hasher),
        Value::Float(number) => (2u8, number.to_bits()).hash(hasher),
        Value::Boolean(flag) => (3u8, flag).hash(hasher),
        Value::Datetime(stamp) => (4u8, stamp.to_string()).hash(hasher),
        Value::Array(items) => {
            (5u8, items.len()).hash(hasher);
            items.iter().for_each(|item| hash_value(item, hasher));
        }
        Value::Table(table) => {
            (6u8, table.len()).hash(hasher);
            for (key, item) in table {
                key.hash(hasher);
                hash_value(item, hasher);
            }
        }
    }
}

fn hash_option(value: Option<&Value>, hasher: &mut DefaultHasher) {
    match value {
        Some(value) => {
            1u8.hash(hasher);
            hash_value(value, hasher);
        }
        None => 0u8.hash(hasher),
    }
}

fn hash_feature_view(value: &Value, hasher: &mut DefaultHasher) {
    let table = value.as_table();
    for key in ["features", "default-features", "default_features"]
        .into_iter()
        .chain(SOURCE_KEYS)
    {
        hash_option(table.and_then(|table| table.get(key)), hasher);
    }
}

#[derive(Clone, Copy)]
struct Request {
    plain: u64,
    strict: u64,
}

fn requirement_text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("version").and_then(Value::as_str))
}

fn requests_by_name(manifest: &Table, shared: &Table) -> HashMap<String, Vec<Request>> {
    let proc_macro = manifest
        .get("lib")
        .and_then(|lib| lib.get("proc-macro").or_else(|| lib.get("proc_macro")))
        .and_then(Value::as_bool)
        == Some(true);
    let mut found: HashMap<String, Vec<Request>> = HashMap::new();
    let mut names_of_key: HashMap<&str, String> = HashMap::new();
    for (table_name, table) in dependency_tables(manifest) {
        for (key, value) in table {
            let name = dependency_name(key, value, shared);
            let inherited = (value.get("workspace").and_then(Value::as_bool) == Some(true))
                .then(|| shared.get(key))
                .flatten();
            let mut hasher = DefaultHasher::new();
            table_name.hash(&mut hasher);
            hash_feature_view(value, &mut hasher);
            match inherited {
                Some(inherited) => {
                    1u8.hash(&mut hasher);
                    hash_feature_view(inherited, &mut hasher);
                }
                None => 0u8.hash(&mut hasher),
            }
            hash_option(value.get("optional"), &mut hasher);
            hash_option(
                inherited.and_then(|value| value.get("optional")),
                &mut hasher,
            );
            proc_macro.hash(&mut hasher);
            let plain = hasher.finish();
            let mut strict = DefaultHasher::new();
            (
                plain,
                key,
                requirement_text(value),
                inherited.and_then(requirement_text),
            )
                .hash(&mut strict);
            found.entry(name.clone()).or_default().push(Request {
                plain,
                strict: strict.finish(),
            });
            names_of_key.insert(key, name);
        }
    }
    if let Some(features) = manifest.get("features").and_then(Value::as_table) {
        for (feature, list) in features {
            for item in list
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let key = item
                    .strip_prefix("dep:")
                    .or_else(|| {
                        item.split_once('/')
                            .map(|(key, _)| key.trim_end_matches('?'))
                    })
                    .unwrap_or(item);
                if let Some(name) = names_of_key.get(key) {
                    let mut hasher = DefaultHasher::new();
                    ("feature", feature, item).hash(&mut hasher);
                    let hash = hasher.finish();
                    found.entry(name.clone()).or_default().push(Request {
                        plain: hash,
                        strict: hash,
                    });
                }
            }
        }
    }
    found
}

struct Workspace<'a> {
    context: &'a Context<'a>,
    relative: PathBuf,
    member_dirs: Vec<PathBuf>,
    names: HashMap<String, PathBuf>,
    overrides: Option<HashSet<PathBuf>>,
    readers: RefCell<BTreeMap<String, Option<VersionReaders>>>,
    base_member_dirs: OnceCell<Vec<PathBuf>>,
    tables: [RefCell<HashMap<PathBuf, Option<Rc<Table>>>>; 2],
    parsed: [OnceCell<Vec<Rc<Table>>>; 2],
    shared: [OnceCell<Table>; 2],
    member_names: OnceCell<BTreeSet<String>>,
    shared_readers: OnceCell<(BTreeSet<PathBuf>, BTreeSet<String>)>,
    lock_graphs: OnceCell<Result<WorkspaceGraphs, String>>,
    stability: OnceCell<Option<Stability>>,
}

impl Workspace<'_> {
    fn base_dirs(&self) -> &[PathBuf] {
        self.base_member_dirs.get_or_init(|| {
            let absolute = self.context.root.join(&self.relative);
            let vfs = BaseVfs {
                head: self.context.vfs,
                changed: self
                    .context
                    .changed
                    .iter()
                    .map(|path| (self.context.root.join(path), self.context.base(path)))
                    .collect(),
            };
            cargo_member_dirs(&absolute, &vfs).unwrap_or_else(|| self.member_dirs.clone())
        })
    }

    fn dirs_of(&self, side: Side) -> &[PathBuf] {
        match side {
            Side::Base => self.base_dirs(),
            Side::Head => &self.member_dirs,
        }
    }

    fn table_at(&self, side: Side, dir: &Path) -> Option<Rc<Table>> {
        let relative = dir.strip_prefix(&self.context.root).unwrap_or(dir);
        if side == Side::Base && !self.context.changed.contains(&relative.join("Cargo.toml")) {
            return self.table_at(Side::Head, dir);
        }
        let slot = &self.tables[usize::from(side == Side::Head)];
        if let Some(found) = slot.borrow().get(dir) {
            return found.clone();
        }
        let found = self
            .manifest_text(side, dir)
            .and_then(|text| text.parse::<Table>().ok())
            .map(Rc::new);
        slot.borrow_mut().insert(dir.to_path_buf(), found.clone());
        found
    }

    fn manifests(&self, side: Side) -> &[Rc<Table>] {
        let slot = &self.parsed[usize::from(side == Side::Head)];
        slot.get_or_init(|| {
            self.dirs_of(side)
                .iter()
                .filter(|dir| dir.starts_with(&self.context.root))
                .filter_map(|dir| self.table_at(side, dir))
                .collect()
        })
    }

    fn members_with_path_dependents(&self) -> Option<BTreeSet<PathBuf>> {
        let mut dirs = BTreeSet::new();
        for dir in &self.member_dirs {
            let found = cargo_dependents(&self.context.root, self.context.vfs, dir)?;
            if found.reaches_override {
                return None;
            }
            dirs.insert(dir.clone());
            dirs.extend(found.dependents);
        }
        Some(dirs)
    }

    fn readers_of(&self, name: &str) -> Option<VersionReaders> {
        if let Some(found) = self.readers.borrow().get(name) {
            return found.clone();
        }
        let found = self.names.get(name).and_then(|dir| {
            let manifest = self.table_at(Side::Head, dir)?;
            Some(version_readers(
                self.context.vfs,
                dir,
                &self.member_dirs,
                &manifest,
                self.workspace_dependencies(Side::Head),
                self.member_names
                    .get_or_init(|| self.names.keys().map(|name| normalized(name)).collect()),
            ))
        });
        self.readers
            .borrow_mut()
            .insert(name.to_string(), found.clone());
        found
    }

    fn resolution_can_follow_versions(&self) -> bool {
        let locked = self
            .context
            .head(&self.relative.join("Cargo.lock"))
            .is_some();
        !locked
            && self
                .overrides
                .as_ref()
                .is_none_or(|targets| !targets.is_empty())
    }

    fn resolve_versioned(&self, starts: &mut Starts) {
        let versioned = std::mem::take(&mut starts.versioned);
        if versioned.is_empty() {
            return;
        }
        if self.resolution_can_follow_versions() {
            starts.members.extend(versioned);
            return;
        }
        for name in versioned {
            let reads = self
                .readers_of(&name)
                .is_none_or(|readers| readers.own.is_some());
            if reads {
                starts.members.insert(name);
            }
        }
        let (own_dirs, members) = self.shared_readers.get_or_init(|| {
            let mut own_dirs = BTreeSet::new();
            let mut members = BTreeSet::new();
            for (name, dir) in &self.names {
                let Some(readers) = self.readers_of(name) else {
                    continue;
                };
                if readers.workspace.is_some() {
                    own_dirs.insert(dir.clone());
                }
                if readers.shared.is_some() {
                    members.insert(name.clone());
                }
            }
            (own_dirs, members)
        });
        starts.own_dirs.extend(own_dirs.iter().cloned());
        starts.members.extend(members.iter().cloned());
    }

    fn manifest_text(&self, side: Side, dir: &Path) -> Option<String> {
        let relative = dir
            .strip_prefix(&self.context.root)
            .unwrap_or(dir)
            .join("Cargo.toml");
        match side {
            Side::Base => self.context.base(&relative),
            Side::Head => self.context.head(&relative),
        }
    }

    fn workspace_dependencies(&self, side: Side) -> &Table {
        let slot = match side {
            Side::Base => &self.shared[0],
            Side::Head => &self.shared[1],
        };
        slot.get_or_init(|| {
            let dir = self.context.root.join(&self.relative);
            self.manifest_text(side, &dir)
                .and_then(|text| text.parse::<Table>().ok())
                .map(|manifest| sub_table(&sub_table(&manifest, "workspace"), "dependencies"))
                .unwrap_or_default()
        })
    }

    fn graph(&self, side: Side) -> Result<Graph, String> {
        let lock = self.relative.join("Cargo.lock");
        let text = match side {
            Side::Base => self.context.base(&lock),
            Side::Head => self.context.head(&lock),
        };
        if let Some(text) = text {
            let graph = Graph::from_lock(&text)?;
            return self.checked(graph, side);
        }
        self.graph_from_manifests(side)
    }

    fn checked(&self, graph: Graph, side: Side) -> Result<Graph, String> {
        if side == Side::Head {
            for name in self.names.keys() {
                let listed = graph
                    .named(name)
                    .iter()
                    .any(|&index| graph.nodes[index].source.is_none());
                if !listed {
                    return Err(format!("Cargo.lock does not list the member {name}"));
                }
            }
        }
        Ok(self.with_dev_edges(graph, side))
    }

    fn graph_from_manifests(&self, side: Side) -> Result<Graph, String> {
        let workspace_dependencies = self.workspace_dependencies(side);
        let mut queue: Vec<PathBuf> = self.member_dirs.clone();
        queue.extend(self.overrides.iter().flatten().cloned());
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut packages = Vec::new();
        while let Some(dir) = queue.pop() {
            if !seen.insert(dir.clone()) {
                continue;
            }
            let text = self
                .manifest_text(side, &dir)
                .ok_or_else(|| format!("the manifest of {} cannot be read", dir.display()))?;
            if side == Side::Base && text.trim().is_empty() {
                continue;
            }
            let manifest: Table = text
                .parse()
                .map_err(|error| format!("a manifest does not parse: {error}"))?;
            let Some(name) = package_name(&manifest) else {
                return Err(format!("{} has no package name", dir.display()));
            };
            if let Some(key) = unresolved_inheritance(&manifest, workspace_dependencies) {
                return Err(format!(
                    "the dependency {key} of {name} inherits a workspace entry that does not exist"
                ));
            }
            let workspace_dir = self.context.root.join(&self.relative);
            for (inherited, path) in declared_paths(&manifest, workspace_dependencies) {
                let base = if inherited { &workspace_dir } else { &dir };
                queue.push(normalize_path(&base.join(path)));
            }
            let version = manifest
                .get("package")
                .and_then(|package| package.get("version"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            packages.push(Package {
                name,
                version,
                dir,
                manifest,
            });
        }
        Ok(self.with_dev_edges(
            Graph::from_manifests(&packages, workspace_dependencies),
            side,
        ))
    }

    fn with_dev_edges(&self, mut graph: Graph, side: Side) -> Graph {
        let workspace_dependencies = self.workspace_dependencies(side);
        let shape = Rc::clone(&graph.shape);
        for (name, dir) in &self.names {
            let Some(manifest) = self.table_at(side, dir) else {
                continue;
            };
            let dev_only = dev_only_names(&manifest, workspace_dependencies);
            if dev_only.is_empty() {
                continue;
            }
            for &parent in shape.by_name.get(name).map_or(&[][..], Vec::as_slice) {
                if shape.nodes[parent].source.is_some() {
                    continue;
                }
                for &child in &shape.nodes[parent].deps {
                    if dev_only.contains(&shape.nodes[child].name) {
                        graph.dev_only.insert((parent, child));
                    }
                }
            }
        }
        graph
    }

    fn graphs(&self) -> &Result<WorkspaceGraphs, String> {
        self.lock_graphs.get_or_init(|| {
            let lock = self.relative.join("Cargo.lock");
            let (base_text, head_text) = (self.context.base(&lock), self.context.head(&lock));
            if let (Some(base), Some(head)) = (&base_text, &head_text) {
                if base == head {
                    let parsed = Graph::from_lock(base)?;
                    let shared = parsed.shared();
                    return Ok(WorkspaceGraphs {
                        base: self.checked(parsed, Side::Base)?,
                        head: self.checked(shared, Side::Head)?,
                    });
                }
            }
            Ok(WorkspaceGraphs {
                base: self.graph(Side::Base)?,
                head: self.graph(Side::Head)?,
            })
        })
    }

    fn stability(&self) -> Option<&Stability> {
        self.stability
            .get_or_init(|| self.compute_stability())
            .as_ref()
    }

    fn compute_stability(&self) -> Option<Stability> {
        let graphs = self.graphs().as_ref().ok()?;
        if !graphs.base.from_lock || !graphs.head.from_lock {
            return None;
        }
        let sides = [(Side::Base, &graphs.base), (Side::Head, &graphs.head)];
        let index = [graphs.base.key_index()?, graphs.head.key_index()?];
        type Requests = HashMap<String, Vec<Request>>;
        let members: Vec<HashMap<String, (&Table, OnceCell<Requests>)>> = sides
            .iter()
            .map(|(side, _)| {
                self.manifests(*side)
                    .iter()
                    .filter_map(|table| {
                        let table: &Table = table;
                        Some((package_name(table)?, (table, OnceCell::new())))
                    })
                    .collect()
            })
            .collect();
        let is_member = |side: usize, graph: &Graph, node: usize| {
            let node = &graph.nodes[node];
            node.source.is_none() && members[side].contains_key(&node.name)
        };
        let member_requests = |side: usize, name: &str| -> &Requests {
            let (table, requests) = &members[side][name];
            requests
                .get_or_init(|| requests_by_name(table, self.workspace_dependencies(sides[side].0)))
        };
        let requested = |side: usize, node: usize| -> Vec<u64> {
            let graph = sides[side].1;
            let name = &graph.nodes[node].name;
            let mut found = Vec::new();
            for &requester in &graph.reverse[node] {
                let entry = &graph.nodes[requester];
                let mut hasher = DefaultHasher::new();
                entry.key.hash(&mut hasher);
                if is_member(side, graph, requester) {
                    found.push(hasher.finish());
                    let declared = member_requests(side, &entry.name).get(name);
                    let several = declared.is_some_and(|requests| requests.len() > 1)
                        && entry
                            .deps
                            .iter()
                            .filter(|dep| graph.nodes[**dep].name == *name)
                            .nth(1)
                            .is_some();
                    for request in declared.into_iter().flatten() {
                        let signature = if several {
                            request.strict
                        } else {
                            request.plain
                        };
                        let mut hasher = DefaultHasher::new();
                        (&entry.key, signature).hash(&mut hasher);
                        found.push(hasher.finish());
                    }
                } else {
                    graph.fingerprint(requester, false).hash(&mut hasher);
                    found.push(hasher.finish());
                }
            }
            found.sort_unstable();
            found.dedup();
            found
        };
        let keys: BTreeSet<&str> = index[0].keys().chain(index[1].keys()).copied().collect();
        let mut affected: BTreeSet<String> = BTreeSet::new();
        let mut tainted: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
        for key in keys {
            let (Some(&old), Some(&new)) = (index[0].get(key), index[1].get(key)) else {
                affected.insert(key.to_string());
                continue;
            };
            let member = is_member(0, sides[0].1, old) && is_member(1, sides[1].1, new);
            if sides[0].1.fingerprint(old, member) != sides[1].1.fingerprint(new, member) {
                affected.insert(key.to_string());
            }
            let leaf =
                sides[0].1.nodes[old].deps.is_empty() && sides[1].1.nodes[new].deps.is_empty();
            if leaf && affected.contains(key) {
                continue;
            }
            if requested(0, old) != requested(1, new) {
                tainted[0].push(old);
                tainted[1].push(new);
            }
        }
        for (side, (_, graph)) in sides.iter().enumerate() {
            for node in graph.below(&tainted[side]) {
                affected.insert(graph.nodes[node].key.clone());
            }
        }
        Some(Stability { affected })
    }

    fn no_effect(&self, name: &str) -> bool {
        let (Some(stability), Ok(graphs)) = (self.stability(), self.graphs()) else {
            return false;
        };
        let untouched = |graph: &Graph| {
            let found = graph.named(name);
            !found.is_empty()
                && found
                    .iter()
                    .all(|&index| !stability.affected.contains(&graph.nodes[index].key))
        };
        untouched(&graphs.base) && untouched(&graphs.head)
    }

    fn dirs_reaching(
        &self,
        graphs: &WorkspaceGraphs,
        names: &BTreeSet<String>,
        forwarding: &BTreeSet<String>,
        local: &BTreeSet<String>,
    ) -> Result<BTreeSet<PathBuf>, String> {
        let mut dirs = BTreeSet::new();
        for graph in [&graphs.base, &graphs.head] {
            let mut starts: Vec<usize> = names
                .iter()
                .flat_map(|name| graph.named(name).iter().copied())
                .collect();
            let local_starts: Vec<usize> = local
                .iter()
                .flat_map(|name| graph.named(name).iter().copied())
                .collect();
            let forwarded: Vec<usize> = forwarding
                .iter()
                .flat_map(|name| graph.named(name).iter().copied())
                .collect();
            if !graph.from_lock
                && forwarded
                    .iter()
                    .any(|&index| graph.nodes[index].dir.is_none())
            {
                return Err(
                    "a feature change can reach more dependencies and the workspace has no Cargo.lock"
                        .to_string(),
                );
            }
            starts.extend(graph.below(&forwarded));
            let reached = graph.reach(&starts, &local_starts);
            if !graph.from_lock {
                let Some(overrides) = &self.overrides else {
                    return Err(
                        "the Cargo overrides cannot be read and the workspace has no Cargo.lock"
                            .to_string(),
                    );
                };
                let hits_override = reached.spreading.iter().any(|&index| {
                    graph.nodes[index]
                        .dir
                        .as_ref()
                        .is_some_and(|dir| overrides.contains(dir))
                });
                if hits_override {
                    return Err(
                        "the change reaches a Cargo override target and the workspace has no Cargo.lock"
                            .to_string(),
                    );
                }
            }
            dirs.extend(graph.member_dirs(&reached.selected, &self.names));
        }
        Ok(dirs)
    }
}

fn summary(names: impl IntoIterator<Item = String>) -> String {
    let names: Vec<String> = names.into_iter().collect();
    let shown: Vec<&str> = names.iter().take(5).map(String::as_str).collect();
    let more = names.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

fn lock_findings(
    workspace: &Workspace,
    path: &Path,
    graphs: &WorkspaceGraphs,
) -> Option<CargoFinding> {
    let member_names: BTreeSet<&String> = workspace.names.keys().collect();
    let base: HashMap<&str, usize> = graphs
        .base
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.key.as_str(), index))
        .collect();
    let head: HashMap<&str, usize> = graphs
        .head
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.key.as_str(), index))
        .collect();
    let dep_keys = |graph: &Graph, node: &Node| -> BTreeSet<String> {
        node.deps
            .iter()
            .map(|&dep| graph.nodes[dep].key.clone())
            .collect()
    };
    let mut changed: BTreeSet<String> = BTreeSet::new();
    let (mut base_starts, mut head_starts) = (Vec::new(), Vec::new());
    for (key, &old_index) in &base {
        let old = &graphs.base.nodes[old_index];
        match head.get(key) {
            None => {
                changed.insert(old.name.clone());
                base_starts.push(old_index);
            }
            Some(&new_index) => {
                let new = &graphs.head.nodes[new_index];
                let member_version_only = old.source.is_none()
                    && member_names.contains(&old.name)
                    && old.version != new.version;
                let version_differs = old.version != new.version && !member_version_only;
                let (old_deps, new_deps) =
                    (dep_keys(&graphs.base, old), dep_keys(&graphs.head, new));
                if old.checksum != new.checksum || version_differs || old_deps != new_deps {
                    changed.insert(old.name.clone());
                    base_starts.push(old_index);
                    head_starts.push(new_index);
                    if old.source.is_none() && !member_names.contains(&old.name) {
                        base_starts.extend(
                            old.deps
                                .iter()
                                .filter(|&&dep| !new_deps.contains(&graphs.base.nodes[dep].key)),
                        );
                        head_starts.extend(
                            new.deps
                                .iter()
                                .filter(|&&dep| !old_deps.contains(&graphs.head.nodes[dep].key)),
                        );
                    }
                }
            }
        }
    }
    for (key, &new_index) in &head {
        if !base.contains_key(key) {
            changed.insert(graphs.head.nodes[new_index].name.clone());
            head_starts.push(new_index);
        }
    }
    if let Some(stability) = workspace.stability() {
        for (graph, starts) in [
            (&graphs.base, &mut base_starts),
            (&graphs.head, &mut head_starts),
        ] {
            for (index, node) in graph.nodes.iter().enumerate() {
                if stability.affected.contains(&node.key) {
                    starts.push(index);
                    changed.insert(node.name.clone());
                }
            }
        }
    }
    let mut dirs = graphs.base.member_dirs(
        &graphs.base.reach(&base_starts, &[]).selected,
        &workspace.names,
    );
    dirs.extend(graphs.head.member_dirs(
        &graphs.head.reach(&head_starts, &[]).selected,
        &workspace.names,
    ));
    if changed.is_empty() {
        return None;
    }
    Some(CargoFinding {
        path: path.to_path_buf(),
        rule: 1,
        reason: format!(
            "rule 1: Cargo.lock entries changed: {}",
            summary(changed.into_iter())
        ),
        selection: CargoSelection::Dirs(dirs),
    })
}

fn lock_metadata_changed(context: &Context, path: &Path) -> bool {
    let mentions = |text: Option<String>| text.is_some_and(|text| text.contains("metadata"));
    if !mentions(context.base(path)) && !mentions(context.head(path)) {
        return false;
    }
    let metadata = |text: Option<String>| {
        text.and_then(|text| text.parse::<Table>().ok())
            .and_then(|table| table.get("metadata").cloned())
    };
    metadata(context.base(path)) != metadata(context.head(path))
}

fn select_all(path: &Path, rule: u8, reason: String) -> CargoFinding {
    CargoFinding {
        path: path.to_path_buf(),
        rule,
        reason: format!("rule {rule}: {reason}"),
        selection: CargoSelection::All,
    }
}

fn analyze_workspace(
    context: &Context,
    relative: &Path,
    paths: &[PathBuf],
    findings: &mut Vec<CargoFinding>,
) {
    let absolute = context.root.join(relative);
    let Some(member_dirs) = cargo_member_dirs(&absolute, context.vfs) else {
        for path in paths {
            findings.push(select_all(
                path,
                4,
                "the workspace members do not resolve".to_string(),
            ));
        }
        return;
    };
    let mut names = HashMap::new();
    let mut head_tables = HashMap::new();
    for dir in &member_dirs {
        let table = dir
            .strip_prefix(&context.root)
            .ok()
            .and_then(|relative| context.head(&relative.join("Cargo.toml")))
            .and_then(|text| text.parse::<Table>().ok())
            .map(Rc::new);
        if let Some(name) = table.as_deref().and_then(package_name) {
            names.insert(name, dir.clone());
        }
        head_tables.insert(dir.clone(), table);
    }
    let overrides = read_manifest(&absolute.join("Cargo.toml"), context.vfs)
        .and_then(|manifest| override_targets(&manifest, &absolute, context.vfs));
    let workspace = Workspace {
        context,
        relative: relative.to_path_buf(),
        member_dirs,
        names,
        overrides,
        readers: RefCell::default(),
        base_member_dirs: OnceCell::new(),
        tables: [RefCell::default(), RefCell::new(head_tables)],
        parsed: [OnceCell::new(), OnceCell::new()],
        shared: [OnceCell::new(), OnceCell::new()],
        member_names: OnceCell::new(),
        shared_readers: OnceCell::new(),
        lock_graphs: OnceCell::new(),
        stability: OnceCell::new(),
    };
    let first = findings.len();
    for path in paths {
        if context.base(path).is_none() {
            findings.push(select_all(
                path,
                4,
                "no base pre-image available".to_string(),
            ));
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) != Some("Cargo.lock") {
            manifest_findings(&workspace, path, findings);
            continue;
        }
        match workspace.graphs() {
            Ok(_) if lock_metadata_changed(context, path) => {
                findings.push(select_all(
                    path,
                    1,
                    "the [metadata] table of the lock changed".to_string(),
                ));
            }
            Ok(graphs) => findings.extend(lock_findings(&workspace, path, graphs)),
            Err(reason) => findings.push(select_all(path, 1, reason.clone())),
        }
    }
    if !relative.as_os_str().is_empty() {
        // Unreadable dependents keep the wide selection: each finding selects all.
        let dirs = workspace.members_with_path_dependents();
        for finding in findings[first..]
            .iter_mut()
            .filter(|finding| finding.rule != 5)
        {
            match (&mut finding.selection, &dirs) {
                (CargoSelection::All, Some(dirs)) => {
                    finding.selection = CargoSelection::Dirs(dirs.clone());
                }
                (CargoSelection::Dirs(selected), Some(dirs)) => {
                    selected.extend(dirs.iter().cloned())
                }
                (selection, None) => *selection = CargoSelection::All,
            }
        }
    }
}

fn manifest_findings(workspace: &Workspace, path: &Path, findings: &mut Vec<CargoFinding>) {
    let context = workspace.context;
    let (base_text, head_text) = (context.base(path), context.head(path));
    if base_text.is_none() && head_text.is_none() {
        findings.push(select_all(
            path,
            4,
            "no text of the manifest is available".to_string(),
        ));
        return;
    }
    let dir = context.root.join(path.parent().unwrap_or(Path::new("")));
    let dir = normalize_path(&dir);
    // The workspace caches the parsed tables. An error text needs the parse again.
    let parse = |text: Option<String>, side: Side| -> Result<Rc<Table>, String> {
        match text {
            None => Ok(Rc::new(Table::new())),
            Some(text) => match workspace.table_at(side, &dir) {
                Some(table) => Ok(table),
                None => text
                    .parse::<Table>()
                    .map(Rc::new)
                    .map_err(|error| format!("a manifest does not parse: {error}")),
            },
        }
    };
    let (base, head) = match (parse(base_text, Side::Base), parse(head_text, Side::Head)) {
        (Ok(base), Ok(head)) => (base, head),
        (Err(reason), _) | (_, Err(reason)) => {
            findings.push(select_all(path, 4, reason));
            return;
        }
    };
    if base == head {
        return;
    }
    let is_member = workspace.member_dirs.contains(&dir);
    let view = WorkspaceView {
        workspace,
        manifest_dir: path.parent().unwrap_or(Path::new("")).to_path_buf(),
        ctx: context,
    };
    let declarations_context = Declarations {
        base_workspace_dependencies: workspace.workspace_dependencies(Side::Base),
        head_workspace_dependencies: workspace.workspace_dependencies(Side::Head),
        workspace,
    };
    for (table, side) in [(&base, Side::Base), (&head, Side::Head)] {
        if let Some(key) = unresolved_inheritance(table, workspace.workspace_dependencies(side)) {
            findings.push(select_all(
                path,
                4,
                format!("the dependency {key} inherits a workspace entry that does not exist"),
            ));
            return;
        }
    }
    let mut starts = Starts::default();
    diff_manifest(&base, &head, &view, &declarations_context, &mut starts);
    if !is_member && head.contains_key("package") {
        starts.own_dirs.insert(dir);
        starts.members.extend(package_name(&head));
        starts.members.extend(package_name(&base));
    }
    if !starts.all.is_empty() {
        findings.push(select_all(path, 4, starts.all.join("; ")));
        return;
    }
    workspace.resolve_versioned(&mut starts);
    let nothing = starts.dependencies.is_empty()
        && starts.declaring.is_empty()
        && starts.local.is_empty()
        && starts.members.is_empty()
        && starts.patched.is_empty()
        && starts.own_dirs.is_empty();
    if nothing {
        return;
    }
    let graphs = match workspace.graphs() {
        Ok(graphs) => graphs,
        Err(reason) => {
            findings.push(select_all(path, 4, reason.clone()));
            return;
        }
    };
    for name in starts.dependencies.iter().chain(&starts.patched) {
        let found = !graphs.base.named(name).is_empty() || !graphs.head.named(name).is_empty();
        if !found {
            findings.push(select_all(
                path,
                if starts.patched.contains(name) { 4 } else { 2 },
                format!("the dependency {name} is in no resolved graph"),
            ));
            return;
        }
    }
    for name in &starts.patched {
        if graphs.base.named(name).is_empty() || graphs.head.named(name).is_empty() {
            findings.push(select_all(
                path,
                4,
                format!("the replaced dependency {name} is not in both graphs"),
            ));
            return;
        }
    }
    if !workspace.relative.as_os_str().is_empty() && !starts.dependencies.is_empty() {
        findings.push(select_all(
            path,
            5,
            format!(
                "dependency changed in a nested workspace: {}",
                summary(starts.dependencies.iter().cloned())
            ),
        ));
    }
    let mut push = |rule: u8,
                    reason: String,
                    names: BTreeSet<String>,
                    forwarding: &BTreeSet<String>,
                    local: &BTreeSet<String>,
                    extra: BTreeSet<PathBuf>| {
        if names.is_empty() && local.is_empty() && extra.is_empty() {
            return;
        }
        let mut dirs = match workspace.dirs_reaching(graphs, &names, forwarding, local) {
            Ok(dirs) => dirs,
            Err(reason) => {
                findings.push(select_all(path, rule, reason));
                return;
            }
        };
        dirs.extend(extra);
        findings.push(CargoFinding {
            path: path.to_path_buf(),
            rule,
            reason,
            selection: CargoSelection::Dirs(dirs),
        });
    };
    let dependency_starts: BTreeSet<String> = starts
        .dependencies
        .iter()
        .chain(&starts.declaring)
        .cloned()
        .collect();
    push(
        2,
        format!(
            "rule 2: dependency changed in {}: {}",
            path.display(),
            summary(starts.dependencies.iter().cloned())
        ),
        dependency_starts,
        &starts.forwarding,
        &starts.local,
        BTreeSet::new(),
    );
    push(
        3,
        format!(
            "rule 3: member changed in {}: {}",
            path.display(),
            summary(starts.members.iter().cloned())
        ),
        starts.members.clone(),
        &BTreeSet::new(),
        &BTreeSet::new(),
        starts.own_dirs.clone(),
    );
    push(
        4,
        format!(
            "rule 4: patch changed in {}: {}",
            path.display(),
            summary(starts.patched.iter().cloned())
        ),
        starts.patched.clone(),
        &starts.patched,
        &BTreeSet::new(),
        BTreeSet::new(),
    );
}

#[cfg(test)]
mod lock_parse_tests {
    use super::*;

    type Row = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Vec<String>,
    );

    fn through_toml(text: &str) -> Vec<Row> {
        let file: LockFile = toml::from_str(text).unwrap();
        file.package
            .into_iter()
            .map(|p| (p.name, p.version, p.source, p.checksum, p.dependencies))
            .collect()
    }

    fn plain(text: &str) -> Option<Vec<Row>> {
        plain_lock_entries(text).map(|packages| {
            packages
                .into_iter()
                .map(|p| (p.name, p.version, p.source, p.checksum, p.dependencies))
                .collect()
        })
    }

    #[test]
    fn plain_reader_matches_toml_on_a_real_lock() {
        let text = include_str!("../../../Cargo.lock");
        let entries = plain(text).expect("the plain reader accepts a lock written by cargo");
        assert!(entries.len() > 100);
        assert_eq!(entries, through_toml(text));
    }

    #[test]
    fn plain_reader_matches_toml_on_each_form() {
        let text = "# comment\nversion = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n \"b 1.0.0\",\n]\n\n[[package]]\nname = \"b\"\nversion = \"1.0.0\"\nsource = \"registry+https://example.invalid/index\"\nchecksum = \"abc\"\ndependencies = []\n";
        assert_eq!(plain(text).unwrap(), through_toml(text));
        let inline =
            "[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\"b\", \"c 1.0.0\"]\n";
        assert_eq!(plain(inline).unwrap(), through_toml(inline));
    }

    #[test]
    fn plain_reader_declines_what_it_does_not_know() {
        let head = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n";
        for tail in [
            "name = \"b\"\n",
            "extra = \"x\"\n",
            "source = \"a\\\"b\"\n",
            "dependencies = [b]\n",
            "\n[metadata]\nk = \"v\"\n",
            "\n[[patch.unused]]\nname = \"p\"\n",
        ] {
            assert!(plain(&format!("{head}{tail}")).is_none(), "{tail}");
        }
        assert!(plain(
            "[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n \"b\",\n"
        )
        .is_none());
        assert!(plain("name = \"a\"\n").is_none());
    }
}
