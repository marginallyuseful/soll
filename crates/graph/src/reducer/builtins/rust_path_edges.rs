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
use soll_parser::rust::{inline_segment_parts, INLINE_PATH_MARKER, NESTED_MOD_SPECIFIER_PREFIX};
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, TargetKind};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{
    topology_with_member_packages, workspace_crates_of, CrateInfo, CrateMap, RUST_KIND,
    RUST_PATH_OVERRIDE,
};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

const USE_KIND: &str = "CrateUse";
const RESOLVED_USE_KIND: &str = "ResolvedCrateUse";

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
    path_modules: bool,
}

struct Pending {
    from: FileId,
    from_rel: String,
    refs: Vec<(String, String)>,
}

impl GraphReducer for RustPathEdgeReducer {
    fn name(&self) -> &str {
        "RustPathEdges"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let has_path_modules = ctx.facts.iter().any(|(_, fact)| {
            fact.category == FileCategory::Source(Language::Rust)
                && (fact.annotations.has(&RUST_PATH_OVERRIDE) || declares_inline_path(fact))
        });
        let mut pending: Vec<Pending> = ctx
            .facts
            .iter()
            .filter(|(_, fact)| fact.category == FileCategory::Source(Language::Rust))
            .filter_map(|(_, fact)| {
                let refs: HashMap<String, String> =
                    fact.annotations.get(&RUST_PATH_REFS).unwrap_or_default();
                let mut refs: Vec<(String, String)> = refs.into_iter().collect();
                refs.extend(crate_uses(ctx, fact, has_path_modules));
                refs.sort();
                refs.dedup();
                if refs.is_empty() {
                    return None;
                }
                Some(Pending {
                    from: fact.file_id,
                    from_rel: fact.path.as_str().to_owned(),
                    refs,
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
            let mut declared = DeclaredModules::default();
            for item in &pending {
                add_edges(
                    ctx,
                    &Crates {
                        maps: [&crate_map, &member_map],
                        member_topology: &member_topology,
                        has_path_modules,
                    },
                    &mut resolvers,
                    &mut trees,
                    &mut declared,
                    item,
                );
            }
        }
        drop_annotations(ctx);
    }
}

fn declares_inline_path(fact: &FileFact) -> bool {
    let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
    kinds.keys().any(|key| key.contains(INLINE_PATH_MARKER))
}

fn crate_uses(
    ctx: &ReducerContext<'_>,
    fact: &FileFact,
    has_path_modules: bool,
) -> Vec<(String, String)> {
    let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
    ctx.graph
        .imports(fact.file_id)
        .filter(|edge| has_path_modules || edge.kind == EdgeKind::Unresolved)
        .filter_map(|edge| Some((edge.kind, ctx.interner.get(edge.raw_specifier?.0)?)))
        .filter_map(|(edge_kind, specifier)| {
            let module = specifier.strip_suffix("::*").unwrap_or(specifier);
            let crate_relative = kinds
                .get(specifier)
                .or_else(|| kinds.get(module))
                .is_some_and(|kind| kind == "CrateRelative");
            let kind = if edge_kind == EdgeKind::Unresolved {
                USE_KIND
            } else {
                RESOLVED_USE_KIND
            };
            crate_relative.then(|| (format!("crate::{module}"), kind.to_owned()))
        })
        .collect()
}

struct Crates<'a> {
    maps: [&'a CrateMap; 2],
    member_topology: &'a WorkspaceTopology,
    has_path_modules: bool,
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
    declared: &mut DeclaredModules,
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
    let mut listed: HashSet<FileId> = HashSet::new();
    for (path, kind) in &item.refs {
        let resolved: Vec<FileId> = if kind == BIN_EXE_KIND {
            let root = bin_target_root(ctx, &from_abs, path);
            files_of(ctx, root)
        } else if kind == USE_KIND || kind == RESOLVED_USE_KIND {
            let narrow = kind == RESOLVED_USE_KIND;
            let used = UsedPath { path, narrow };
            used_module_files(ctx, crate_info, used, &from_abs, resolver, trees, declared)
        } else {
            let found: Vec<PathBuf> =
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
                        _ => item_owners(
                            ctx, crate_info, specifier, &from_abs, kind, resolver, trees,
                        ),
                    }
                });
            let mut found = files_of(ctx, found);
            if owners.has_path_modules && kind == "CrateRelative" {
                let used = UsedPath { path, narrow: true };
                found.extend(used_module_files(
                    ctx, crate_info, used, &from_abs, resolver, trees, declared,
                ));
            }
            found
        };
        for to in resolved {
            if to != item.from && ctx.graph.node(to).is_some() && listed.insert(to) {
                targets.push(to);
            }
        }
    }
    let mut existing: HashSet<FileId> = ctx.graph.imports(item.from).map(|edge| edge.to).collect();
    for to in targets {
        if !existing.insert(to) {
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

fn files_of(ctx: &mut ReducerContext<'_>, paths: impl IntoIterator<Item = PathBuf>) -> Vec<FileId> {
    paths
        .into_iter()
        .filter_map(|path| {
            let rel = RootRelativePath::from_absolute(&normalize_path(&path), ctx.root)?;
            Some(FileId::from_root_relative(&rel, ctx.interner))
        })
        .collect()
}

struct UsedPath<'a> {
    path: &'a str,
    narrow: bool,
}

fn used_module_files(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    used: UsedPath<'_>,
    from_abs: &Path,
    resolver: &RustResolver,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    declared: &mut DeclaredModules,
) -> Vec<FileId> {
    let Some(specifier) = used.path.strip_prefix("crate::") else {
        return Vec::new();
    };
    let segments: Vec<&str> = specifier.split("::").collect();
    let kind = RustImportKind::CrateRelative;
    let owners = candidate_owners(ctx, crate_info, specifier, from_abs, kind, resolver);
    let owners = if used.narrow {
        owners_with_path_modules(ctx, owners, from_abs, trees)
    } else {
        owners_declaring(ctx, owners, from_abs, trees)
    };
    owners
        .iter()
        .flat_map(|root| module_files_of_path(ctx, root, &segments, declared))
        .collect()
}

fn module_files_of_path(
    ctx: &ReducerContext<'_>,
    root_file: &Path,
    segments: &[&str],
    declared: &mut DeclaredModules,
) -> Vec<FileId> {
    let Some(root_rel) = RootRelativePath::from_absolute(&normalize_path(root_file), ctx.root)
    else {
        return Vec::new();
    };
    let Some(root) = ctx.interner.lookup(root_rel.as_str()).map(FileId::new) else {
        return Vec::new();
    };
    let key = (root, segments.join("::"));
    if let Some(done) = declared.walked.get(&key) {
        return done.clone();
    }
    let mut ends = OrderedSet::default();
    let mut passed = OrderedSet::default();
    let mut open = vec![(root, 0, false, false)];
    let mut seen: HashSet<(FileId, usize, bool, bool)> = open.iter().copied().collect();
    let mut next_state = 0;
    while let Some(&(current, start, through_path, hopped)) = open.get(next_state) {
        next_state += 1;
        let mut advanced = false;
        if start < segments.len() {
            let modules = declared_modules(ctx, declared, current);
            for inline in [false, true] {
                let longest = (start + 1..=segments.len()).rev().find_map(|end| {
                    let hits = modules.named(inline, &segments[start..end].join("::"))?;
                    Some((end, hits))
                });
                let Some((end, hits)) = longest else {
                    continue;
                };
                advanced = true;
                for module in hits {
                    let through = through_path || module.through_path;
                    if through {
                        passed.insert(module.to);
                    }
                    let state = (module.to, end, through, true);
                    if seen.insert(state) {
                        open.push(state);
                    }
                }
            }
        }
        if !advanced && hopped {
            ends.insert(current);
        }
    }
    let mut files = ends;
    for file in passed.items {
        files.insert(file);
    }
    declared.walked.insert(key, files.items.clone());
    files.items
}

#[derive(Default)]
struct OrderedSet {
    items: Vec<FileId>,
    members: HashSet<FileId>,
}

impl OrderedSet {
    fn insert(&mut self, file: FileId) {
        if self.members.insert(file) {
            self.items.push(file);
        }
    }
}

struct DeclaredModule {
    to: FileId,
    through_path: bool,
}

#[derive(Default)]
struct FileModules {
    modules: Vec<DeclaredModule>,
    by_name: [HashMap<String, Vec<usize>>; 2],
}

impl FileModules {
    fn named(&self, inline: bool, name: &str) -> Option<impl Iterator<Item = &DeclaredModule>> {
        let indexes = self.by_name[usize::from(inline)].get(name)?;
        Some(indexes.iter().map(|index| &self.modules[*index]))
    }
}

#[derive(Default)]
struct DeclaredModules {
    files: HashMap<FileId, FileModules>,
    walked: HashMap<(FileId, String), Vec<FileId>>,
}

fn declared_modules<'a>(
    ctx: &ReducerContext<'_>,
    cache: &'a mut DeclaredModules,
    file: FileId,
) -> &'a FileModules {
    cache.files.entry(file).or_insert_with(|| {
        let mut found = FileModules::default();
        let mut listed: HashSet<(bool, String, FileId)> = HashSet::new();
        let Some(fact) = ctx.facts.get(file) else {
            return found;
        };
        let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
        let overrides: HashMap<String, Vec<String>> = fact
            .annotations
            .get(&RUST_PATH_OVERRIDE)
            .unwrap_or_default();
        for edge in ctx.graph.imports(file) {
            if edge.kind != EdgeKind::Resolved {
                continue;
            }
            let Some(raw) = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0)) else {
                continue;
            };
            if kinds.get(raw).map(String::as_str) != Some("ModDeclaration") {
                continue;
            }
            let inline = raw.contains(INLINE_PATH_MARKER);
            let name = module_name(raw);
            if !listed.insert((inline, name.clone(), edge.to)) {
                continue;
            }
            found.by_name[usize::from(inline)]
                .entry(name)
                .or_default()
                .push(found.modules.len());
            found.modules.push(DeclaredModule {
                to: edge.to,
                through_path: overrides.contains_key(raw) || inline,
            });
        }
        found
    })
}

fn module_name(specifier: &str) -> String {
    let path = specifier
        .strip_prefix(NESTED_MOD_SPECIFIER_PREFIX)
        .unwrap_or(specifier);
    path.split("::")
        .map(|segment| inline_segment_parts(segment).0)
        .collect::<Vec<_>>()
        .join("::")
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
    let owners = candidate_owners(ctx, crate_info, specifier, from_abs, kind, resolver);
    if kind == RustImportKind::CrateRelative {
        owners_declaring(ctx, owners, from_abs, trees)
    } else {
        owners
    }
}

fn candidate_owners(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    specifier: &str,
    from_abs: &Path,
    kind: RustImportKind,
    resolver: &RustResolver,
) -> Vec<PathBuf> {
    let Some(root) = resolver.module_file_of_item(specifier, from_abs, kind, ctx.vfs) else {
        return Vec::new();
    };
    let mut owners = vec![root];
    if kind == RustImportKind::CrateRelative {
        let root_dir = owners[0].parent().map(Path::to_path_buf);
        let siblings: Vec<PathBuf> = crate_info
            .target_roots
            .iter()
            .filter(|target| target.parent().map(Path::to_path_buf) == root_dir)
            .filter(|target| !owners.contains(target))
            .cloned()
            .collect();
        owners.extend(siblings);
    }
    owners
}

fn owners_with_path_modules(
    ctx: &ReducerContext<'_>,
    owners: Vec<PathBuf>,
    from_abs: &Path,
    trees: &mut HashMap<PathBuf, ModuleTree>,
) -> Vec<PathBuf> {
    let from = RootRelativePath::from_absolute(&normalize_path(from_abs), ctx.root)
        .and_then(|rel| ctx.interner.lookup(rel.as_str()).map(FileId::new));
    for owner in &owners {
        trees
            .entry(owner.clone())
            .or_insert_with(|| module_tree(ctx, owner));
    }
    let has_file: Vec<bool> = owners
        .iter()
        .map(|owner| from.is_some_and(|from| trees[owner].files.contains(&from)))
        .collect();
    let any_has_file = has_file.contains(&true);
    owners
        .into_iter()
        .zip(has_file)
        .filter(|(owner, has_file)| (*has_file || !any_has_file) && trees[owner].path_modules)
        .map(|(owner, _)| owner)
        .collect()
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
                .or_insert_with(|| module_tree(ctx, owner))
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

fn module_tree(ctx: &ReducerContext<'_>, root_file: &Path) -> ModuleTree {
    let mut tree = ModuleTree {
        files: HashSet::new(),
        readable: true,
        path_modules: false,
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
        let Some(fact) = ctx.facts.get(file) else {
            tree.readable = false;
            continue;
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
        if fact.annotations.has(&RUST_PATH_OVERRIDE)
            || declared
                .iter()
                .any(|(specifier, _)| specifier.contains(INLINE_PATH_MARKER))
        {
            tree.path_modules = true;
        }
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
        if hides_modules {
            tree.readable = false;
        }
        stack.extend(declared.into_iter().map(|(_, to)| to));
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
