use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{FileCategory, FileId, Language, WorkspaceTopology};
use soll_discovery::cargo::build_cargo_crate_map;
use soll_facts::custom::rust_includes::RUST_INCLUDES;
use soll_facts::custom::rust_path_refs::{
    BIN_EXE_KIND, BIN_EXE_PREFIX, RUST_PATH_REFS, RUST_TREE_ITEMS,
};
use soll_facts::types::FileFact;
use soll_parser::rust::GLOB_SPECIFIER_SUFFIX;
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, TargetKind};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{
    topology_with_member_packages, workspace_crates_of, CrateInfo, CrateMap, RUST_KIND,
};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

const USE_KIND: &str = "CrateUse";

#[derive(Debug, Default)]
pub struct RustPathEdgeReducer;

impl RustPathEdgeReducer {
    pub fn new() -> Self {
        Self
    }
}

struct ModuleTree {
    files: HashSet<FileId>,
    readable: bool,
}

struct Pending {
    from: FileId,
    from_rel: String,
    refs: Vec<(String, String)>,
    crate_uses: Vec<String>,
}

impl GraphReducer for RustPathEdgeReducer {
    fn name(&self) -> &str {
        "RustPathEdges"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let mut pending: Vec<Pending> = ctx
            .facts
            .iter()
            .filter(|(_, fact)| fact.category == FileCategory::Source(Language::Rust))
            .filter_map(|(_, fact)| {
                let refs: HashMap<String, String> =
                    fact.annotations.get(&RUST_PATH_REFS).unwrap_or_default();
                let mut refs: Vec<(String, String)> = refs.into_iter().collect();
                let kinds: HashMap<String, String> =
                    fact.annotations.get(&RUST_KIND).unwrap_or_default();
                refs.extend(unresolved_crate_uses(ctx, fact, &kinds));
                refs.sort();
                refs.dedup();
                let mut crate_uses = crate_uses_of(kinds);
                crate_uses.sort();
                if refs.is_empty() && crate_uses.is_empty() {
                    return None;
                }
                Some(Pending {
                    from: fact.file_id,
                    from_rel: fact.path.as_str().to_owned(),
                    refs,
                    crate_uses,
                })
            })
            .collect();
        pending.sort_by(|left, right| left.from_rel.cmp(&right.from_rel));
        if !pending.is_empty() {
            let cargo_map = build_cargo_crate_map(ctx.root, ctx.vfs);
            let crate_map = CrateMap::build(ctx.root, ctx.topology, &cargo_map, ctx.vfs, false);
            let member_topology = topology_with_member_packages(ctx.root, ctx.topology, ctx.vfs);
            let member_map =
                CrateMap::build(ctx.root, &member_topology, &cargo_map, ctx.vfs, false);
            let mut resolvers: HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)> =
                HashMap::new();
            let mut trees: HashMap<PathBuf, ModuleTree> = HashMap::new();
            let mut cache = TargetCache::default();
            for item in &pending {
                add_edges(
                    ctx,
                    &Crates {
                        maps: [&crate_map, &member_map],
                        member_topology: &member_topology,
                    },
                    &mut resolvers,
                    &mut trees,
                    &mut cache,
                    item,
                );
            }
        }
        drop_annotations(ctx);
    }
}

fn crate_uses_of(kinds: HashMap<String, String>) -> Vec<String> {
    kinds
        .into_iter()
        .filter(|(_, kind)| kind == "CrateRelative")
        .map(|(specifier, _)| {
            let module = specifier.strip_suffix(GLOB_SPECIFIER_SUFFIX);
            module.map_or(specifier.clone(), str::to_owned)
        })
        .filter(|specifier| !specifier.is_empty())
        .collect()
}

fn unresolved_crate_uses(
    ctx: &ReducerContext<'_>,
    fact: &FileFact,
    kinds: &HashMap<String, String>,
) -> Vec<(String, String)> {
    ctx.graph
        .imports(fact.file_id)
        .filter(|edge| edge.kind == EdgeKind::Unresolved)
        .filter_map(|edge| ctx.interner.get(edge.raw_specifier?.0))
        .filter_map(|specifier| {
            let module = specifier.strip_suffix("::*").unwrap_or(specifier);
            let crate_relative = kinds
                .get(specifier)
                .or_else(|| kinds.get(module))
                .is_some_and(|kind| kind == "CrateRelative");
            crate_relative.then(|| (format!("crate::{module}"), USE_KIND.to_owned()))
        })
        .collect()
}

struct Crates<'a> {
    maps: [&'a CrateMap; 2],
    member_topology: &'a WorkspaceTopology,
}

fn owning_crate<'a>(
    ctx: &ReducerContext<'_>,
    crates: &'a Crates<'_>,
    from_abs: &Path,
    from_rel: &str,
) -> Option<&'a Arc<CrateInfo>> {
    if let Some(info) = crates.maps[0].find_owning_crate(from_rel) {
        return Some(info);
    }
    let info = crates.maps[1].find_owning_crate(from_rel)?;
    let nearest = package_dir_of(from_abs, ctx.root, ctx.vfs)?;
    (normalize_path(&nearest) == normalize_path(&info.crate_dir)).then_some(info)
}

fn add_edges(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    resolvers: &mut HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)>,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    cache: &mut TargetCache,
    item: &Pending,
) {
    let from_abs = ctx.root.join(&item.from_rel);
    let Some(crate_info) = owning_crate(ctx, owners, &from_abs, &item.from_rel) else {
        return;
    };
    let (resolver, crates) = resolvers
        .entry(crate_info.crate_root.clone())
        .or_insert_with(|| resolver_of(ctx, owners.member_topology, crate_info));
    let mut targets: Vec<FileId> = Vec::new();
    let target_dirs = target_dirs_of(ctx, crate_info, trees, cache, item, &from_abs);
    for (path, kind) in &item.refs {
        let resolved: Vec<PathBuf> = if kind == BIN_EXE_KIND {
            bin_target_root(ctx, &from_abs, path).into_iter().collect()
        } else if kind == USE_KIND {
            let mut files = used_module_files(
                ctx,
                crate_info,
                path,
                &from_abs,
                resolver,
                trees,
                &mut cache.decls,
            );
            files.extend(target_use_files(ctx, cache, &target_dirs, path));
            files
        } else {
            classify(path, kind, crates).map_or_else(Vec::new, |(kind, specifier)| {
                match resolver.resolve_with_kind(
                    specifier,
                    &from_abs,
                    kind,
                    None,
                    ctx.interner,
                    ctx.vfs,
                ) {
                    Ok(ResolvedModule::Source { path, .. }) => vec![path],
                    _ => item_owners(ctx, crate_info, specifier, &from_abs, kind, resolver, trees),
                }
            })
        };
        let mut resolved = resolved;
        if kind == "CrateRelative" {
            if let Some(specifier) = path.strip_prefix("crate::") {
                resolved.extend(target_module_files(
                    ctx,
                    resolver,
                    cache,
                    &target_dirs,
                    specifier,
                    &from_abs,
                ));
            }
        }
        push_targets(ctx, item, resolved, &mut targets);
    }
    for specifier in &item.crate_uses {
        let files = target_module_files(ctx, resolver, cache, &target_dirs, specifier, &from_abs);
        push_targets(ctx, item, files, &mut targets);
    }
    for to in targets {
        if ctx.graph.imports(item.from).any(|edge| edge.to == to) {
            continue;
        }
        ctx.graph.add_edge(FileEdge {
            from: item.from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }
}

fn push_targets(
    ctx: &mut ReducerContext<'_>,
    item: &Pending,
    paths: Vec<PathBuf>,
    targets: &mut Vec<FileId>,
) {
    for path in paths {
        let Some(rel) = RootRelativePath::from_absolute(&normalize_path(&path), ctx.root) else {
            continue;
        };
        let to = FileId::from_root_relative(&rel, ctx.interner);
        if to != item.from && ctx.graph.node(to).is_some() && !targets.contains(&to) {
            targets.push(to);
        }
    }
}

#[derive(Default)]
struct TargetIndex {
    roots: Vec<PathBuf>,
    by_file: HashMap<FileId, Vec<usize>>,
}

struct DirGroup {
    id: usize,
    dir: PathBuf,
    roots: Vec<usize>,
}

#[derive(Default)]
struct TargetDirs {
    index: Arc<TargetIndex>,
    groups: Vec<DirGroup>,
}

type ProbeKey = (PathBuf, String);

struct FileDecls {
    by_first: HashMap<String, Vec<(Vec<String>, FileId)>>,
    shape: usize,
}

#[derive(Default)]
struct GroupHeads {
    by_first: HashMap<String, Vec<Vec<(Vec<String>, FileId)>>>,
}

#[derive(Default)]
struct Declarations {
    files: HashMap<FileId, FileDecls>,
    shapes: HashMap<Vec<(String, FileId)>, usize>,
}

#[derive(Default)]
struct TargetCache {
    indexes: HashMap<PathBuf, Arc<TargetIndex>>,
    group_ids: HashMap<(PathBuf, Vec<usize>), usize>,
    probes: HashMap<ProbeKey, Option<(PathBuf, FileId)>>,
    declared: HashMap<(usize, String), Option<PathBuf>>,
    module_files: HashMap<(usize, String), Vec<PathBuf>>,
    heads: HashMap<usize, GroupHeads>,
    decls: Declarations,
}

fn target_dirs_of(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    cache: &mut TargetCache,
    item: &Pending,
    from_abs: &Path,
) -> TargetDirs {
    if item.crate_uses.is_empty() && !item.refs.iter().any(|(_, kind)| kind == "CrateRelative") {
        return TargetDirs::default();
    }
    let index = cache
        .indexes
        .entry(crate_info.crate_root.clone())
        .or_insert_with(|| {
            let mut index = TargetIndex::default();
            let mut nodes = TreeNodes::new();
            for root in crate_info
                .harness_roots
                .iter()
                .filter(|root| **root != crate_info.crate_root)
            {
                let tree = trees
                    .entry(root.clone())
                    .or_insert_with(|| module_tree(ctx, root, &mut nodes));
                for file in &tree.files {
                    index
                        .by_file
                        .entry(*file)
                        .or_default()
                        .push(index.roots.len());
                }
                index.roots.push(root.clone());
            }
            Arc::new(index)
        })
        .clone();
    let mut groups: Vec<DirGroup> = Vec::new();
    for &position in index.by_file.get(&item.from).into_iter().flatten() {
        let Some(dir) = index.roots[position]
            .parent()
            .filter(|dir| from_abs.starts_with(dir))
        else {
            continue;
        };
        match groups.iter_mut().find(|group| group.dir == dir) {
            Some(group) => group.roots.push(position),
            None => groups.push(DirGroup {
                id: 0,
                dir: dir.to_path_buf(),
                roots: vec![position],
            }),
        }
    }
    for group in &mut groups {
        let next = cache.group_ids.len();
        let key = (crate_info.crate_root.clone(), group.roots.clone());
        group.id = *cache.group_ids.entry(key).or_insert(next);
    }
    TargetDirs { index, groups }
}

fn target_module_files(
    ctx: &mut ReducerContext<'_>,
    resolver: &RustResolver,
    cache: &mut TargetCache,
    targets: &TargetDirs,
    specifier: &str,
    from_abs: &Path,
) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for group in &targets.groups {
        let declared_key = (group.id, specifier.to_owned());
        if !cache.declared.contains_key(&declared_key) {
            let key = (group.dir.clone(), specifier.to_owned());
            if !cache.probes.contains_key(&key) {
                let found = match resolver.resolve_crate_relative_from(
                    &group.dir,
                    specifier,
                    from_abs,
                    ctx.interner,
                    ctx.vfs,
                ) {
                    Ok(ResolvedModule::Source { path, .. }) => {
                        RootRelativePath::from_absolute(&normalize_path(&path), ctx.root)
                            .and_then(|rel| ctx.interner.lookup(rel.as_str()))
                            .map(|id| (path, FileId::new(id)))
                    }
                    _ => None,
                };
                cache.probes.insert(key.clone(), found);
            }
            let declared = cache.probes[&key].as_ref().filter(|(_, id)| {
                targets.index.by_file.get(id).is_some_and(|owners| {
                    group
                        .roots
                        .iter()
                        .any(|root| owners.binary_search(root).is_ok())
                })
            });
            let declared = declared.map(|(path, _)| path.clone());
            cache.declared.insert(declared_key.clone(), declared);
        }
        if let Some(path) = &cache.declared[&declared_key] {
            if !files.contains(path) {
                files.push(path.clone());
            }
        }
    }
    files
}

fn target_use_files(
    ctx: &ReducerContext<'_>,
    cache: &mut TargetCache,
    targets: &TargetDirs,
    path: &str,
) -> Vec<PathBuf> {
    let Some(specifier) = path.strip_prefix("crate::") else {
        return Vec::new();
    };
    let segments: Vec<&str> = specifier.split("::").collect();
    let mut files: Vec<PathBuf> = Vec::new();
    for group in &targets.groups {
        if !cache.heads.contains_key(&group.id) {
            let heads = heads_of(ctx, &mut cache.decls, targets, group);
            cache.heads.insert(group.id, heads);
        }
        let found = cache
            .module_files
            .entry((group.id, specifier.to_owned()))
            .or_insert_with(|| {
                let mut states: Vec<(FileId, usize)> = Vec::new();
                for list in cache.heads[&group.id]
                    .by_first
                    .get(segments[0])
                    .into_iter()
                    .flatten()
                {
                    if let Some((declared, to)) = pick_declared(list, &segments) {
                        let state = (*to, declared.len());
                        if !states.contains(&state) {
                            states.push(state);
                        }
                    }
                }
                let mut found: Vec<PathBuf> = Vec::new();
                for (file, start) in states {
                    let file = walk_declared(ctx, &mut cache.decls, file, start, 1, &segments);
                    if let Some(file) = file.filter(|file| !found.contains(file)) {
                        found.push(file);
                    }
                }
                found
            });
        for file in found.iter() {
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
    }
    files
}

fn heads_of(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    targets: &TargetDirs,
    group: &DirGroup,
) -> GroupHeads {
    let mut shapes: HashSet<usize> = HashSet::new();
    let mut seen: HashSet<(String, Vec<(Vec<String>, FileId)>)> = HashSet::new();
    let mut heads = GroupHeads::default();
    for &position in &group.roots {
        let Some(file) = file_id_of(ctx, &targets.index.roots[position]) else {
            continue;
        };
        let Some(decl) = declarations_of(ctx, decls, file) else {
            continue;
        };
        if !shapes.insert(decl.shape) {
            continue;
        }
        for (first, list) in &decl.by_first {
            if seen.insert((first.clone(), list.clone())) {
                heads
                    .by_first
                    .entry(first.clone())
                    .or_default()
                    .push(list.clone());
            }
        }
    }
    heads
}

fn file_id_of(ctx: &ReducerContext<'_>, path: &Path) -> Option<FileId> {
    let rel = RootRelativePath::from_absolute(&normalize_path(path), ctx.root)?;
    ctx.interner.lookup(rel.as_str()).map(FileId::new)
}

fn used_module_files(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    path: &str,
    from_abs: &Path,
    resolver: &RustResolver,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    decls: &mut Declarations,
) -> Vec<PathBuf> {
    let Some(specifier) = path.strip_prefix("crate::") else {
        return Vec::new();
    };
    let segments: Vec<&str> = specifier.split("::").collect();
    let kind = RustImportKind::CrateRelative;
    item_owners(ctx, crate_info, specifier, from_abs, kind, resolver, trees)
        .iter()
        .filter_map(|root| module_file_of_path(ctx, decls, root, &segments))
        .collect()
}

fn declarations_of<'a>(
    ctx: &ReducerContext<'_>,
    decls: &'a mut Declarations,
    file: FileId,
) -> Option<&'a FileDecls> {
    if let Entry::Vacant(entry) = decls.files.entry(file) {
        let kinds: HashMap<String, String> = ctx
            .facts
            .get(file)?
            .annotations
            .get(&RUST_KIND)
            .unwrap_or_default();
        let mut names: HashMap<String, FileId> = HashMap::new();
        for edge in ctx
            .graph
            .imports(file)
            .filter(|edge| edge.kind == EdgeKind::Resolved)
        {
            let Some(raw) = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0)) else {
                continue;
            };
            if kinds.get(raw).map(String::as_str) == Some("ModDeclaration") {
                names.entry(raw.to_owned()).or_insert(edge.to);
            }
        }
        let mut signature: Vec<(String, FileId)> = names.into_iter().collect();
        signature.sort_by(|left, right| left.0.cmp(&right.0));
        let mut ranked: Vec<(bool, &str, FileId)> = signature
            .iter()
            .map(|(raw, to)| match raw.strip_prefix("mod ") {
                Some(name) => (true, name, *to),
                None => (false, raw.as_str(), *to),
            })
            .collect();
        ranked.sort_by_key(|(prefixed, name, _)| {
            (std::cmp::Reverse(name.split("::").count()), *prefixed)
        });
        let mut by_first: HashMap<String, Vec<(Vec<String>, FileId)>> = HashMap::new();
        for (_, name, to) in ranked {
            let segments: Vec<String> = name.split("::").map(str::to_owned).collect();
            by_first
                .entry(segments[0].clone())
                .or_default()
                .push((segments, to));
        }
        let next = decls.shapes.len();
        let shape = *decls.shapes.entry(signature).or_insert(next);
        entry.insert(FileDecls { by_first, shape });
    }
    decls.files.get(&file)
}

fn pick_declared<'a>(
    candidates: &'a [(Vec<String>, FileId)],
    rest: &[&str],
) -> Option<&'a (Vec<String>, FileId)> {
    candidates.iter().find(|(declared, _)| {
        declared.len() <= rest.len() && declared.iter().zip(rest).all(|(left, right)| left == right)
    })
}

fn module_file_of_path(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    root_file: &Path,
    segments: &[&str],
) -> Option<PathBuf> {
    let current = file_id_of(ctx, root_file)?;
    walk_declared(ctx, decls, current, 0, 0, segments)
}

fn walk_declared(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    mut current: FileId,
    mut start: usize,
    mut hops: usize,
    segments: &[&str],
) -> Option<PathBuf> {
    while start < segments.len() {
        let decl = declarations_of(ctx, decls, current)?;
        let rest = &segments[start..];
        let next = decl
            .by_first
            .get(rest[0])
            .and_then(|candidates| pick_declared(candidates, rest));
        let Some((declared, to)) = next else {
            break;
        };
        current = *to;
        start += declared.len();
        hops += 1;
    }
    if hops == 0 {
        return None;
    }
    let path = ctx.interner.get(current.0)?;
    Some(ctx.root.join(path))
}

fn item_owners(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    specifier: &str,
    from_abs: &Path,
    kind: RustImportKind,
    resolver: &RustResolver,
    trees: &mut HashMap<PathBuf, ModuleTree>,
) -> Vec<PathBuf> {
    match resolver.module_file_of_item(specifier, from_abs, kind, ctx.vfs) {
        Some(root) if kind == RustImportKind::CrateRelative => {
            let root_dir = root.parent().map(Path::to_path_buf);
            let mut owners = vec![root];
            owners.extend(
                crate_info
                    .target_roots
                    .iter()
                    .filter(|target| target.parent().map(Path::to_path_buf) == root_dir)
                    .filter(|target| !owners.contains(target))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            owners_declaring(ctx, owners, from_abs, trees)
        }
        Some(owner) => vec![owner],
        None => Vec::new(),
    }
}

fn owners_declaring(
    ctx: &ReducerContext<'_>,
    owners: Vec<PathBuf>,
    from_abs: &Path,
    trees: &mut HashMap<PathBuf, ModuleTree>,
) -> Vec<PathBuf> {
    let Some(from_rel) = RootRelativePath::from_absolute(&normalize_path(from_abs), ctx.root)
    else {
        return owners;
    };
    let from = ctx.interner.lookup(from_rel.as_str()).map(FileId::new);
    let Some(from) = from else {
        return owners;
    };
    let has_file: Vec<bool> = owners
        .iter()
        .map(|owner| {
            trees
                .entry(owner.clone())
                .or_insert_with(|| module_tree(ctx, owner, &mut TreeNodes::new()))
                .files
                .contains(&from)
        })
        .collect();
    if !has_file.contains(&true) {
        return owners;
    }
    owners
        .into_iter()
        .zip(has_file)
        .filter(|(owner, has_file)| *has_file || !trees[owner].readable)
        .map(|(owner, _)| owner)
        .collect()
}

struct TreeNode {
    children: Vec<FileId>,
    readable: bool,
}

type TreeNodes = HashMap<FileId, TreeNode>;

fn tree_node_of<'a>(
    ctx: &ReducerContext<'_>,
    nodes: &'a mut TreeNodes,
    file: FileId,
) -> &'a TreeNode {
    nodes.entry(file).or_insert_with(|| {
        let Some(fact) = ctx.facts.get(file) else {
            return TreeNode {
                children: Vec::new(),
                readable: false,
            };
        };
        let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
        let declared: Vec<(String, FileId)> = ctx
            .graph
            .imports(file)
            .filter_map(|edge| {
                let specifier = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0))?;
                (kinds.get(specifier).map(String::as_str) == Some("ModDeclaration"))
                    .then(|| (specifier.to_owned(), edge.to))
            })
            .collect();
        let items: HashMap<String, String> =
            fact.annotations.get(&RUST_TREE_ITEMS).unwrap_or_default();
        let includes: HashMap<String, String> =
            fact.annotations.get(&RUST_INCLUDES).unwrap_or_default();
        let hides_modules = items.keys().any(|key| {
            key.starts_with("Item:")
                || key.starts_with("Attr:")
                || key.starts_with("Nested:")
                || key
                    .strip_prefix("Mod:")
                    .is_some_and(|name| !declared.iter().any(|(declared, _)| declared == name))
        }) || includes.values().any(|name| name == "include");
        TreeNode {
            children: declared.into_iter().map(|(_, to)| to).collect(),
            readable: !hides_modules,
        }
    })
}

fn module_tree(ctx: &ReducerContext<'_>, root_file: &Path, nodes: &mut TreeNodes) -> ModuleTree {
    let mut tree = ModuleTree {
        files: HashSet::new(),
        readable: true,
    };
    let Some(root_rel) = RootRelativePath::from_absolute(&normalize_path(root_file), ctx.root)
    else {
        tree.readable = false;
        return tree;
    };
    let Some(root_id) = ctx.interner.lookup(root_rel.as_str()).map(FileId::new) else {
        tree.readable = false;
        return tree;
    };
    let mut stack = vec![root_id];
    while let Some(file) = stack.pop() {
        if !tree.files.insert(file) {
            continue;
        }
        let node = tree_node_of(ctx, nodes, file);
        if !node.readable {
            tree.readable = false;
        }
        stack.extend(node.children.iter().copied());
    }
    tree
}

fn bin_target_root(ctx: &ReducerContext<'_>, from_abs: &Path, reference: &str) -> Option<PathBuf> {
    let name = reference.strip_prefix(BIN_EXE_PREFIX)?;
    let package_dir = package_dir_of(from_abs, ctx.root, ctx.vfs)?;
    cargo_targets(&package_dir, ctx.vfs)
        .into_iter()
        .find(|target| target.kind == TargetKind::Bin && target.name == name)
        .map(|target| target.root)
}

fn resolver_of(
    ctx: &ReducerContext<'_>,
    member_topology: &WorkspaceTopology,
    crate_info: &CrateInfo,
) -> (RustResolver, HashMap<String, PathBuf>) {
    let mut crates = workspace_crates_of(ctx.topology, ctx.root, crate_info);
    for (name, dir) in workspace_crates_of(member_topology, ctx.root, crate_info) {
        crates.entry(name).or_insert(dir);
    }
    let resolver = RustResolver::new(
        crate_info.crate_root.clone(),
        crate_info.crate_src_dir.clone(),
        crates.clone(),
        DepScope::Prod,
    )
    .with_target_roots(crate_info.target_roots.clone());
    (resolver, crates)
}

fn classify<'p>(
    path: &'p str,
    kind: &str,
    crates: &HashMap<String, PathBuf>,
) -> Option<(RustImportKind, &'p str)> {
    match kind {
        "CrateRelative" => Some((RustImportKind::CrateRelative, path.strip_prefix("crate::")?)),
        "SelfRelative" => Some((RustImportKind::SelfRelative, path.strip_prefix("self::")?)),
        "SuperRelative" => Some((RustImportKind::SuperRelative, path.strip_prefix("super::")?)),
        "ExternCrate" => {
            let name = path.split("::").next()?;
            crates
                .contains_key(name)
                .then_some((RustImportKind::ExternCrate, path))
        }
        _ => None,
    }
}

fn drop_annotations(ctx: &mut ReducerContext<'_>) {
    let carriers: Vec<FileId> = ctx
        .graph
        .nodes_by_path()
        .filter(|node| {
            node.annotations.has(&RUST_PATH_REFS) || node.annotations.has(&RUST_TREE_ITEMS)
        })
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&RUST_PATH_REFS);
            node.annotations.remove(&RUST_TREE_ITEMS);
        }
    }
}
