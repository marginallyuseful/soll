use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{FileCategory, FileId, Language, WorkspaceTopology};
use soll_discovery::cargo::build_cargo_crate_map;
use soll_facts::custom::rust_includes::RUST_INCLUDES;
use soll_facts::custom::rust_items::{declared_items, ItemDecl};
use soll_facts::custom::rust_path_refs::{
    BIN_EXE_KIND, BIN_EXE_PREFIX, MACRO_KIND_PREFIX, RUST_PATH_REFS, RUST_TREE_ITEMS,
};
use soll_facts::types::FileFact;
use soll_parser::rust::{
    inline_segment_parts, GLOB_SPECIFIER_SUFFIX, INLINE_PATH_MARKER, NESTED_MOD_SPECIFIER_PREFIX,
};
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, TargetKind};
use soll_resolver::rust::{DepScope, LibEntries, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{
    standalone_crate_info, topology_with_member_packages, workspace_crates_of, CrateInfo, CrateMap,
    RUST_KIND, RUST_PATH_OVERRIDE,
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
    without_inline: Option<Box<ModuleTree>>,
}

impl ModuleTree {
    fn of_main(&self) -> &ModuleTree {
        self.without_inline.as_deref().unwrap_or(self)
    }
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
                let kinds: HashMap<String, String> =
                    fact.annotations.get(&RUST_KIND).unwrap_or_default();
                refs.extend(crate_uses(ctx, fact, &kinds, has_path_modules));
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
            let lib_entries = LibEntries::enabled();
            let package_dirs = RefCell::new(HashMap::new());
            let standalone = RefCell::new(HashMap::new());
            let bin_targets = RefCell::new(HashMap::new());
            let mut caches = Caches::default();
            for item in &pending {
                add_edges(
                    ctx,
                    &Crates {
                        maps: [&crate_map, &member_map],
                        member_topology: &member_topology,
                        lib_entries: &lib_entries,
                        package_dirs: &package_dirs,
                        standalone: &standalone,
                        bin_targets: &bin_targets,
                        has_path_modules,
                    },
                    &mut caches,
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

fn crate_uses(
    ctx: &ReducerContext<'_>,
    fact: &FileFact,
    kinds: &HashMap<String, String>,
    has_path_modules: bool,
) -> Vec<(String, String)> {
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

type Resolvers = HashMap<(PathBuf, PathBuf), (Id, RustResolver, HashMap<String, PathBuf>)>;
type BinTargets = HashMap<PathBuf, Rc<Vec<(String, PathBuf)>>>;

struct Crates<'a> {
    maps: [&'a CrateMap; 2],
    member_topology: &'a WorkspaceTopology,
    lib_entries: &'a LibEntries,
    package_dirs: &'a RefCell<HashMap<PathBuf, Option<PathBuf>>>,
    standalone: &'a RefCell<HashMap<PathBuf, Option<Arc<CrateInfo>>>>,
    bin_targets: &'a RefCell<BinTargets>,
    has_path_modules: bool,
}

impl Crates<'_> {
    fn nearest_package_dir(&self, ctx: &ReducerContext<'_>, file: &Path) -> Option<PathBuf> {
        let parent = file.parent()?.to_path_buf();
        self.package_dirs
            .borrow_mut()
            .entry(parent)
            .or_insert_with(|| {
                package_dir_of(file, ctx.root, ctx.vfs).map(|dir| normalize_path(&dir))
            })
            .clone()
    }

    fn standalone_crate(&self, ctx: &ReducerContext<'_>, dir: &Path) -> Option<Arc<CrateInfo>> {
        self.standalone
            .borrow_mut()
            .entry(dir.to_path_buf())
            .or_insert_with(|| standalone_crate_info(dir, ctx.root, ctx.vfs).map(Arc::new))
            .clone()
    }

    fn bin_target_root(
        &self,
        ctx: &ReducerContext<'_>,
        from_abs: &Path,
        reference: &str,
    ) -> Option<PathBuf> {
        let name = reference.strip_prefix(BIN_EXE_PREFIX)?;
        let package_dir = self.nearest_package_dir(ctx, from_abs)?;
        let targets = Rc::clone(
            self.bin_targets
                .borrow_mut()
                .entry(package_dir.clone())
                .or_insert_with(|| {
                    Rc::new(
                        cargo_targets(&package_dir, ctx.vfs)
                            .into_iter()
                            .filter(|target| target.kind == TargetKind::Bin)
                            .map(|target| (target.name, target.root))
                            .collect(),
                    )
                }),
        );
        targets
            .iter()
            .find(|(bin, _)| bin == name)
            .map(|(_, root)| root.clone())
    }
}

fn owning_crates(
    ctx: &ReducerContext<'_>,
    crates: &Crates<'_>,
    from_abs: &Path,
    from_rel: &str,
) -> Vec<Arc<CrateInfo>> {
    let nearest = crates.nearest_package_dir(ctx, from_abs);
    let mut owners: Vec<Arc<CrateInfo>> = Vec::new();
    if let Some(info) = crates.maps[0].find_owning_crate(from_rel) {
        owners.push(Arc::clone(info));
    } else if let Some(info) = crates.maps[1].find_owning_crate(from_rel) {
        if nearest.as_deref() == Some(normalize_path(&info.crate_dir).as_path()) {
            owners.push(Arc::clone(info));
        }
    }
    let nearest_is_owner = owners
        .iter()
        .any(|info| nearest.as_deref() == Some(normalize_path(&info.crate_dir).as_path()));
    if !nearest_is_owner {
        owners.extend(nearest.and_then(|dir| crates.standalone_crate(ctx, &dir)));
    }
    owners
}

#[derive(Default)]
struct Caches {
    resolvers: Resolvers,
    trees: HashMap<PathBuf, ModuleTree>,
    declared: DeclaredModules,
    items: ItemIndex,
    cache: TargetCache,
}

#[allow(clippy::too_many_arguments)]
fn add_edges(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    caches: &mut Caches,
    item: &Pending,
) {
    let from_abs = ctx.root.join(&item.from_rel);
    for crate_info in owning_crates(ctx, owners, &from_abs, &item.from_rel) {
        add_edges_of(ctx, owners, caches, item, &crate_info);
    }
}

fn add_edges_of(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    caches: &mut Caches,
    item: &Pending,
    crate_info: &CrateInfo,
) {
    let Caches {
        resolvers,
        trees,
        declared,
        items,
        cache,
    } = caches;
    let from_abs = ctx.root.join(&item.from_rel);
    let from_abs = from_abs.as_path();
    let next_scope = resolvers.len() as Id;
    let (scope, resolver, crates) = resolvers
        .entry((crate_info.crate_dir.clone(), crate_info.crate_root.clone()))
        .or_insert_with(|| {
            let (resolver, crates) = resolver_of(ctx, owners, crate_info);
            (next_scope, resolver, crates)
        });
    let scope = *scope;
    let mut targets: Vec<FileId> = Vec::new();
    let mut listed: HashSet<FileId> = HashSet::new();
    let mut pushed: HashSet<*const Vec<FileId>> = HashSet::new();
    let target_dirs = target_dirs_of(ctx, crate_info, cache, item, from_abs);
    for (path, kind) in &item.refs {
        let mut in_targets: Vec<Rc<Vec<FileId>>> = Vec::new();
        let mut resolved: Vec<FileId> = if kind == BIN_EXE_KIND {
            let root: Vec<PathBuf> = owners
                .bin_target_root(ctx, from_abs, path)
                .into_iter()
                .collect();
            files_of(ctx, root)
        } else if kind == USE_KIND || kind == RESOLVED_USE_KIND {
            let narrow = kind == RESOLVED_USE_KIND;
            let used = UsedPath { path, narrow };
            let files =
                used_module_files(ctx, crate_info, used, from_abs, resolver, trees, declared);
            if kind == USE_KIND {
                in_targets = target_use_files(ctx, cache, &target_dirs, path);
            }
            files
        } else if let Some(plain) = kind.strip_prefix(MACRO_KIND_PREFIX) {
            let mut located: Vec<PathBuf> = classify(path, plain, crates)
                .map(|(kind, specifier)| {
                    locate_item(ctx, resolver, scope, items, from_abs, kind, specifier)
                })
                .unwrap_or_default();
            if plain == "CrateRelative" && path.matches("::").count() == 1 {
                let root_item = plain_reference(
                    ctx,
                    crate_info,
                    resolver,
                    trees,
                    crates,
                    from_abs,
                    (path, plain),
                );
                for file in root_item {
                    if !located.contains(&file) {
                        located.push(file);
                    }
                }
            }
            files_of(ctx, located)
        } else {
            let mut found = plain_reference(
                ctx,
                crate_info,
                resolver,
                trees,
                crates,
                from_abs,
                (path, kind),
            );
            if kind == "ExternCrate" {
                found.extend(aliased_crate_entry(ctx, owners, crate_info, path, from_abs));
            }
            let mut found = files_of(ctx, found);
            if owners.has_path_modules && kind == "CrateRelative" {
                let used = UsedPath { path, narrow: true };
                found.extend(used_module_files(
                    ctx, crate_info, used, from_abs, resolver, trees, declared,
                ));
            }
            found
        };
        if kind == "CrateRelative" {
            if let Some(specifier) = path.strip_prefix("crate::") {
                let files =
                    target_module_files(ctx, resolver, cache, &target_dirs, specifier, from_abs);
                resolved.extend(files_of(ctx, files));
            }
        }
        for to in resolved {
            push_target(ctx, item, to, &mut targets, &mut listed);
        }
        for found in in_targets {
            if !pushed.insert(Rc::as_ptr(&found)) {
                continue;
            }
            for &to in found.iter() {
                push_target(ctx, item, to, &mut targets, &mut listed);
            }
        }
    }
    for specifier in &item.crate_uses {
        let files = target_module_files(ctx, resolver, cache, &target_dirs, specifier, from_abs);
        for to in files_of(ctx, files) {
            push_target(ctx, item, to, &mut targets, &mut listed);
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

fn plain_reference(
    ctx: &mut ReducerContext<'_>,
    crate_info: &CrateInfo,
    resolver: &RustResolver,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    crates: &HashMap<String, PathBuf>,
    from_abs: &Path,
    (path, kind): (&str, &str),
) -> Vec<PathBuf> {
    classify(path, kind, crates).map_or_else(Vec::new, |(kind, specifier)| {
        match resolver.resolve_with_kind(specifier, from_abs, kind, None, ctx.interner, ctx.vfs) {
            Ok(ResolvedModule::Source { path, .. }) => vec![path],
            _ => item_owners(ctx, crate_info, specifier, from_abs, kind, resolver, trees),
        }
    })
}

fn aliased_crate_entry(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    crate_info: &CrateInfo,
    path: &str,
    from_abs: &Path,
) -> Option<PathBuf> {
    let name = path.split("::").next()?;
    let alias_dir = crate_info
        .prod_deps
        .get(name)
        .or_else(|| crate_info.dev_deps.get(name))?;
    let alias_only = HashMap::from([(name.to_owned(), alias_dir.clone())]);
    let alias_resolver = RustResolver::new(
        crate_info.crate_root.clone(),
        crate_info.crate_src_dir.clone(),
        alias_only,
        DepScope::Prod,
    )
    .with_lib_entries(owners.lib_entries.clone());
    match alias_resolver.resolve_with_kind(
        path,
        from_abs,
        RustImportKind::ExternCrate,
        None,
        ctx.interner,
        ctx.vfs,
    ) {
        Ok(ResolvedModule::Source { path, .. }) => Some(path),
        _ => None,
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

fn push_target(
    ctx: &ReducerContext<'_>,
    item: &Pending,
    to: FileId,
    targets: &mut Vec<FileId>,
    seen: &mut HashSet<FileId>,
) {
    if to != item.from && ctx.graph.node(to).is_some() && seen.insert(to) {
        targets.push(to);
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
type PackageKey = (PathBuf, PathBuf);

type Candidates = Vec<(Vec<String>, FileId)>;

struct FileDecls {
    by_first: HashMap<String, Candidates>,
    shape: usize,
}

#[derive(Default)]
struct GroupHeads {
    by_first: HashMap<String, Vec<Candidates>>,
}

#[derive(Default)]
struct Declarations {
    files: HashMap<FileId, FileDecls>,
    shapes: HashMap<Vec<(String, FileId)>, usize>,
}

#[derive(Default)]
struct TargetCache {
    indexes: HashMap<PackageKey, Arc<TargetIndex>>,
    group_ids: HashMap<(PackageKey, Vec<usize>), usize>,
    probes: HashMap<ProbeKey, Option<(PathBuf, FileId)>>,
    declared: HashMap<(usize, String), Option<PathBuf>>,
    module_files: HashMap<(usize, String), Rc<Vec<FileId>>>,
    walks: WalkTrie,
    heads: HashMap<usize, GroupHeads>,
    fast: HashMap<(usize, String), Option<FastSet>>,
    decls: Declarations,
}

fn target_dirs_of(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    cache: &mut TargetCache,
    item: &Pending,
    from_abs: &Path,
) -> TargetDirs {
    if item.crate_uses.is_empty() && !item.refs.iter().any(|(_, kind)| kind == "CrateRelative") {
        return TargetDirs::default();
    }
    let package = (crate_info.crate_dir.clone(), crate_info.crate_root.clone());
    let index = cache
        .indexes
        .entry(package.clone())
        .or_insert_with(|| {
            let mut index = TargetIndex::default();
            let mut nodes = TreeNodes::new();
            for root in crate_info
                .harness_roots
                .iter()
                .filter(|root| **root != crate_info.crate_root)
            {
                for file in target_tree_files(ctx, root, &mut nodes) {
                    index
                        .by_file
                        .entry(file)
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
        let key = (package.clone(), group.roots.clone());
        group.id = *cache.group_ids.entry(key).or_insert(next);
    }
    TargetDirs { index, groups }
}

type TreeNodes = HashMap<FileId, Vec<FileId>>;

fn declared_children(ctx: &ReducerContext<'_>, file: FileId) -> Vec<FileId> {
    let Some(fact) = ctx.facts.get(file) else {
        return Vec::new();
    };
    let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
    ctx.graph
        .imports(file)
        .filter(|edge| {
            let specifier = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0));
            specifier.and_then(|raw| kinds.get(raw)).map(String::as_str) == Some("ModDeclaration")
        })
        .map(|edge| edge.to)
        .collect()
}

fn target_tree_files(ctx: &ReducerContext<'_>, root: &Path, nodes: &mut TreeNodes) -> Vec<FileId> {
    let mut found: Vec<FileId> = Vec::new();
    let mut seen: HashSet<FileId> = HashSet::new();
    let mut stack: Vec<FileId> = file_id_of(ctx, root).into_iter().collect();
    while let Some(file) = stack.pop() {
        if !seen.insert(file) {
            continue;
        }
        found.push(file);
        let children = nodes
            .entry(file)
            .or_insert_with(|| declared_children(ctx, file));
        stack.extend(children.iter().copied());
    }
    found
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
) -> Vec<Rc<Vec<FileId>>> {
    let Some(specifier) = path.strip_prefix("crate::") else {
        return Vec::new();
    };
    let segments: Vec<&str> = specifier.split("::").collect();
    let mut files: Vec<Rc<Vec<FileId>>> = Vec::new();
    for group in &targets.groups {
        if !cache.heads.contains_key(&group.id) {
            let heads = heads_of(ctx, &mut cache.decls, targets, group);
            cache.heads.insert(group.id, heads);
        }
        let fast_key = (group.id, segments[0].to_owned());
        if !cache.fast.contains_key(&fast_key) {
            let fast = fast_set_of(ctx, &mut cache.decls, &cache.heads[&group.id], segments[0]);
            cache.fast.insert(fast_key.clone(), fast);
        }
        if let Some(fast) = &cache.fast[&fast_key] {
            let stops = segments.len() == 1 || !fast.advance.contains(segments[1]);
            if stops {
                let stopped = if segments.len() == 1 {
                    &fast.all
                } else {
                    &fast.readable
                };
                if !files.iter().any(|known| Rc::ptr_eq(known, stopped)) {
                    files.push(Rc::clone(stopped));
                }
                continue;
            }
        }
        let key = (group.id, specifier.to_owned());
        if !cache.module_files.contains_key(&key) {
            let walked = walk_trie(
                ctx,
                &mut cache.decls,
                &mut cache.walks,
                &cache.heads[&group.id],
                group.id,
                &segments,
            );
            cache.module_files.insert(key.clone(), walked);
        }
        let found = Rc::clone(&cache.module_files[&key]);
        let found = &found;
        if !files.iter().any(|known| Rc::ptr_eq(known, found)) {
            files.push(Rc::clone(found));
        }
    }
    files
}

#[derive(Clone, Copy)]
enum Source {
    Head(usize),
    File(FileId),
}

#[derive(Clone, Copy)]
struct Walker {
    order: usize,
    source: Source,
    start: usize,
}

struct FinalSet {
    id: usize,
    pairs: Vec<(usize, FileId)>,
    files: Rc<Vec<FileId>>,
}

type Finals = Rc<FinalSet>;

struct Plain {
    usable: bool,
    reactive: HashMap<String, Vec<usize>>,
    finals: Vec<(usize, usize, FileId)>,
    unreadable: Vec<(usize, usize, FileId)>,
    child: Option<usize>,
}

struct WalkNode {
    live: Vec<Walker>,
    finals: Finals,
    unreadable: Vec<(usize, FileId)>,
    children: HashMap<String, usize>,
    plain: Option<Plain>,
}

struct Settled {
    live: Vec<Walker>,
    finals: Vec<(usize, usize, FileId)>,
    unreadable: Vec<(usize, usize, FileId)>,
}

const PLAIN_SEGMENT: &str = "\u{0}";

#[derive(Default)]
struct WalkTrie {
    nodes: Vec<WalkNode>,
    roots: HashMap<(usize, String), usize>,
    sets: HashMap<(usize, Vec<(usize, FileId)>), Finals>,
    count: usize,
}

enum Moved {
    Final(FileId),
    Live(Walker),
    Unreadable(FileId),
    Dropped,
}

enum Decision {
    Stay,
    Stop,
    Move(FileId, usize),
}

fn note_names(
    candidates: &Candidates,
    rest: &[&str],
    probe: Option<&mut Vec<String>>,
) -> Option<()> {
    let probe = probe?;
    let last = rest.len().checked_sub(1)?;
    for (declared, _) in candidates {
        if declared.len() > last && declared[..last].iter().zip(rest).all(|(l, r)| l == r) {
            probe.push(declared[last].clone());
        }
    }
    Some(())
}

fn decide(
    candidates: Option<&Candidates>,
    segments: &[&str],
    start: usize,
    complete: bool,
    probe: Option<&mut Vec<String>>,
) -> Decision {
    let Some(candidates) = candidates else {
        return Decision::Stop;
    };
    let rest = &segments[start..];
    note_names(candidates, rest, probe);
    let matches =
        |declared: &[String]| declared.iter().zip(rest).all(|(left, right)| left == right);
    if !complete
        && candidates
            .iter()
            .any(|(declared, _)| declared.len() > rest.len() && matches(declared))
    {
        return Decision::Stay;
    }
    match candidates
        .iter()
        .find(|(declared, _)| declared.len() <= rest.len() && matches(declared))
    {
        Some((declared, to)) => Decision::Move(*to, start + declared.len()),
        None => Decision::Stop,
    }
}

fn move_walker(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    lists: &[Candidates],
    mut walker: Walker,
    segments: &[&str],
    complete: bool,
    mut probe: Option<&mut Vec<String>>,
) -> Moved {
    loop {
        let file = match walker.source {
            Source::Head(index) => {
                let decision = decide(
                    Some(&lists[index]),
                    segments,
                    walker.start,
                    complete,
                    probe.as_deref_mut(),
                );
                match decision {
                    Decision::Stay => return Moved::Live(walker),
                    Decision::Stop => return Moved::Dropped,
                    Decision::Move(to, start) => {
                        walker.source = Source::File(to);
                        walker.start = start;
                        continue;
                    }
                }
            }
            Source::File(file) => file,
        };
        let Some(decl) = declarations_of(ctx, decls, file) else {
            return if walker.start == segments.len() {
                Moved::Unreadable(file)
            } else {
                Moved::Dropped
            };
        };
        if walker.start == segments.len() {
            return if decl.by_first.is_empty() || complete {
                Moved::Final(file)
            } else {
                Moved::Live(walker)
            };
        }
        if walker.start + 1 == segments.len() {
            if let Some(names) = probe.as_deref_mut() {
                names.extend(decl.by_first.keys().cloned());
            }
        }
        match decide(
            decl.by_first.get(segments[walker.start]),
            segments,
            walker.start,
            complete,
            probe.as_deref_mut(),
        ) {
            Decision::Stay => return Moved::Live(walker),
            Decision::Stop => return Moved::Final(file),
            Decision::Move(to, start) => {
                walker.source = Source::File(to);
                walker.start = start;
            }
        }
    }
}

fn extend_finals(trie: &mut WalkTrie, base: &Finals, mut added: Vec<(usize, FileId)>) -> Finals {
    if added.is_empty() {
        return Rc::clone(base);
    }
    added.sort_by_key(|(order, _)| *order);
    let key = (base.id, added);
    if let Some(known) = trie.sets.get(&key) {
        return Rc::clone(known);
    }
    let mut pairs: Vec<(usize, FileId)> = Vec::with_capacity(base.pairs.len() + key.1.len());
    let mut left = base.pairs.iter().peekable();
    let mut right = key.1.iter().peekable();
    loop {
        let take_left = match (left.peek(), right.peek()) {
            (Some(l), Some(r)) => l.0 <= r.0,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        pairs.extend(if take_left { left.next() } else { right.next() }.copied());
    }
    let mut seen: HashSet<FileId> = HashSet::new();
    let files = pairs
        .iter()
        .map(|(_, file)| *file)
        .filter(|file| seen.insert(*file))
        .collect();
    trie.count += 1;
    let set = Rc::new(FinalSet {
        id: trie.count,
        pairs,
        files: Rc::new(files),
    });
    trie.sets.insert(key, Rc::clone(&set));
    set
}

fn settle_walkers(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    lists: &[Candidates],
    walkers: &[Walker],
    segments: &[&str],
    mut probes: Option<&mut Vec<Vec<String>>>,
) -> Settled {
    let mut settled = Settled {
        live: Vec::new(),
        finals: Vec::new(),
        unreadable: Vec::new(),
    };
    let mut known: HashSet<(usize, usize)> = HashSet::new();
    let mut by_state: HashMap<(FileId, usize), usize> = HashMap::new();
    for (position, walker) in walkers.iter().enumerate() {
        let mut names: Vec<String> = Vec::new();
        let probe = probes.is_some().then_some(&mut names);
        let moved = move_walker(ctx, decls, lists, *walker, segments, false, probe);
        if let Some(all) = probes.as_deref_mut() {
            all.push(names);
        }
        match moved {
            Moved::Final(file) => settled.finals.push((position, walker.order, file)),
            Moved::Unreadable(file) => settled.unreadable.push((position, walker.order, file)),
            Moved::Live(next) => match next.source {
                Source::File(file) => match by_state.entry((file, next.start)) {
                    Entry::Vacant(slot) => {
                        slot.insert(settled.live.len());
                        settled.live.push(next);
                    }
                    Entry::Occupied(slot) => {
                        let kept = &mut settled.live[*slot.get()];
                        kept.order = kept.order.min(next.order);
                    }
                },
                Source::Head(index) => {
                    if known.insert((index, next.start)) {
                        settled.live.push(next);
                    }
                }
            },
            Moved::Dropped => {}
        }
    }
    settled
}

fn orders(pairs: &[(usize, usize, FileId)]) -> Vec<(usize, FileId)> {
    pairs
        .iter()
        .map(|&(_, order, file)| (order, file))
        .collect()
}

fn settle(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    trie: &mut WalkTrie,
    lists: &[Candidates],
    walkers: &[Walker],
    base: &Finals,
    segments: &[&str],
) -> WalkNode {
    let settled = settle_walkers(ctx, decls, lists, walkers, segments, None);
    WalkNode {
        live: settled.live,
        finals: extend_finals(trie, base, orders(&settled.finals)),
        unreadable: orders(&settled.unreadable),
        children: HashMap::new(),
        plain: None,
    }
}

fn plain_of(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    lists: &[Candidates],
    walkers: &[Walker],
    prefix: &[&str],
) -> Plain {
    let mut segments: Vec<&str> = prefix.to_vec();
    segments.push(PLAIN_SEGMENT);
    let mut probes: Vec<Vec<String>> = Vec::with_capacity(walkers.len());
    let settled = settle_walkers(ctx, decls, lists, walkers, &segments, Some(&mut probes));
    let mut reactive: HashMap<String, Vec<usize>> = HashMap::new();
    for (position, names) in probes.into_iter().enumerate() {
        for name in names {
            let positions = reactive.entry(name).or_default();
            if positions.last() != Some(&position) {
                positions.push(position);
            }
        }
    }
    Plain {
        usable: settled.live.is_empty(),
        reactive,
        finals: settled.finals,
        unreadable: settled.unreadable,
        child: None,
    }
}

fn push_node(trie: &mut WalkTrie, node: WalkNode) -> usize {
    trie.nodes.push(node);
    trie.nodes.len() - 1
}

fn child_of(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    trie: &mut WalkTrie,
    lists: &[Candidates],
    at: usize,
    segments: &[&str],
) -> usize {
    let (prefix, last) = segments.split_at(segments.len() - 1);
    let name = last[0];
    if let Some(&child) = trie.nodes[at].children.get(name) {
        return child;
    }
    let live = trie.nodes[at].live.clone();
    let base = Rc::clone(&trie.nodes[at].finals);
    if trie.nodes[at].plain.is_none() {
        let plain = plain_of(ctx, decls, lists, &live, prefix);
        trie.nodes[at].plain = Some(plain);
    }
    let route = match &trie.nodes[at].plain {
        None => Route::Full,
        Some(plain) if !plain.usable => Route::Full,
        Some(plain) => match (plain.reactive.get(name), plain.child) {
            (Some(positions), _) => Route::Reacting(positions.clone()),
            (None, Some(child)) => return child,
            (None, None) => Route::Plain,
        },
    };
    let node = match route {
        Route::Full => settle(ctx, decls, trie, lists, &live, &base, segments),
        Route::Plain => {
            let (finals, unreadable) = plain_pairs(&trie.nodes[at], &HashSet::new());
            let node = WalkNode {
                live: Vec::new(),
                finals: extend_finals(trie, &base, finals),
                unreadable,
                children: HashMap::new(),
                plain: None,
            };
            let child = push_node(trie, node);
            if let Some(plain) = &mut trie.nodes[at].plain {
                plain.child = Some(child);
            }
            return child;
        }
        Route::Reacting(positions) => {
            let skip: HashSet<usize> = positions.iter().copied().collect();
            let (mut finals, mut unreadable) = plain_pairs(&trie.nodes[at], &skip);
            let reacting: Vec<Walker> = positions.iter().map(|&position| live[position]).collect();
            let settled = settle_walkers(ctx, decls, lists, &reacting, segments, None);
            finals.extend(orders(&settled.finals));
            unreadable.extend(orders(&settled.unreadable));
            WalkNode {
                live: settled.live,
                finals: extend_finals(trie, &base, finals),
                unreadable,
                children: HashMap::new(),
                plain: None,
            }
        }
    };
    let child = push_node(trie, node);
    trie.nodes[at].children.insert(name.to_owned(), child);
    child
}

enum Route {
    Full,
    Plain,
    Reacting(Vec<usize>),
}

type Pairs = Vec<(usize, FileId)>;

fn plain_pairs(node: &WalkNode, skip: &HashSet<usize>) -> (Pairs, Pairs) {
    let Some(plain) = &node.plain else {
        return (Vec::new(), Vec::new());
    };
    let keep = |pairs: &[(usize, usize, FileId)]| -> Pairs {
        pairs
            .iter()
            .filter(|(position, _, _)| !skip.contains(position))
            .map(|&(_, order, file)| (order, file))
            .collect()
    };
    (keep(&plain.finals), keep(&plain.unreadable))
}

fn walk_trie(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    trie: &mut WalkTrie,
    heads: &GroupHeads,
    group: usize,
    segments: &[&str],
) -> Rc<Vec<FileId>> {
    let lists: &[Candidates] = heads
        .by_first
        .get(segments[0])
        .map_or(&[], |lists| lists.as_slice());
    let root_key = (group, segments[0].to_owned());
    let mut at = match trie.roots.get(&root_key) {
        Some(&node) => node,
        None => {
            let walkers: Vec<Walker> = (0..lists.len())
                .map(|index| Walker {
                    order: index,
                    source: Source::Head(index),
                    start: 0,
                })
                .collect();
            let empty: Finals = Rc::new(FinalSet {
                id: 0,
                pairs: Vec::new(),
                files: Rc::new(Vec::new()),
            });
            let node = settle(ctx, decls, trie, lists, &walkers, &empty, &segments[..1]);
            trie.nodes.push(node);
            trie.roots.insert(root_key, trie.nodes.len() - 1);
            trie.nodes.len() - 1
        }
    };
    for depth in 1..segments.len() {
        if trie.nodes[at].live.is_empty() {
            return Rc::clone(&trie.nodes[at].finals.files);
        }
        at = child_of(ctx, decls, trie, lists, at, &segments[..=depth]);
    }
    let live = trie.nodes[at].live.clone();
    let base = Rc::clone(&trie.nodes[at].finals);
    let mut finals: Vec<(usize, FileId)> = trie.nodes[at].unreadable.clone();
    for walker in &live {
        match move_walker(ctx, decls, lists, *walker, segments, true, None) {
            Moved::Final(file) | Moved::Unreadable(file) => finals.push((walker.order, file)),
            Moved::Live(_) | Moved::Dropped => {}
        }
    }
    Rc::clone(&extend_finals(trie, &base, finals).files)
}

struct FastSet {
    all: Rc<Vec<FileId>>,
    readable: Rc<Vec<FileId>>,
    advance: HashSet<String>,
}

fn fast_set_of(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    heads: &GroupHeads,
    first: &str,
) -> Option<FastSet> {
    let lists = heads.by_first.get(first)?;
    if lists
        .iter()
        .flatten()
        .any(|(declared, _)| declared.len() != 1)
    {
        return None;
    }
    let mut all: Vec<FileId> = Vec::new();
    let mut readable: Vec<FileId> = Vec::new();
    let mut known: HashSet<FileId> = HashSet::new();
    let mut advance: HashSet<String> = HashSet::new();
    for (_, to) in lists.iter().filter_map(|list| list.first()) {
        if !known.insert(*to) {
            continue;
        }
        all.push(*to);
        if let Some(decl) = declarations_of(ctx, decls, *to) {
            readable.push(*to);
            advance.extend(decl.by_first.keys().cloned());
        }
    }
    Some(FastSet {
        all: Rc::new(all),
        readable: Rc::new(readable),
        advance,
    })
}

fn heads_of(
    ctx: &ReducerContext<'_>,
    decls: &mut Declarations,
    targets: &TargetDirs,
    group: &DirGroup,
) -> GroupHeads {
    let mut shapes: HashSet<usize> = HashSet::new();
    let mut seen: HashSet<(String, Candidates)> = HashSet::new();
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
                let reach = segments
                    .len()
                    .min(start + modules.longest[usize::from(inline)]);
                let longest = (start + 1..=reach).rev().find_map(|end| {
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
    longest: [usize; 2],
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
            let longest = &mut found.longest[usize::from(inline)];
            *longest = (*longest).max(name.split("::").count());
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
        let mut ranked: Vec<(bool, String, FileId)> = signature
            .iter()
            .map(|(raw, to)| {
                let prefixed = raw.starts_with(NESTED_MOD_SPECIFIER_PREFIX);
                (prefixed, module_name(raw), *to)
            })
            .collect();
        ranked.sort_by_key(|(prefixed, name, _)| {
            (std::cmp::Reverse(name.split("::").count()), *prefixed)
        });
        let mut by_first: HashMap<String, Candidates> = HashMap::new();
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
                .of_main()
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
        .filter(|(owner, has_file)| *has_file || !trees[owner].of_main().readable)
        .map(|(owner, _)| owner)
        .collect()
}

fn module_tree(ctx: &ReducerContext<'_>, root_file: &Path) -> ModuleTree {
    let mut tree = walk_module_tree(ctx, root_file, false);
    if tree.has_inline_declaration {
        tree.tree.without_inline = Some(Box::new(walk_module_tree(ctx, root_file, true).tree));
    }
    tree.tree
}

struct Walked {
    tree: ModuleTree,
    has_inline_declaration: bool,
}

fn walk_module_tree(ctx: &ReducerContext<'_>, root_file: &Path, skip_inline: bool) -> Walked {
    let mut has_inline_declaration = false;
    let mut tree = ModuleTree {
        files: HashSet::new(),
        readable: true,
        path_modules: false,
        without_inline: None,
    };
    let Some(root_rel) = RootRelativePath::from_absolute(&normalize_path(root_file), ctx.root)
    else {
        tree.readable = false;
        return Walked {
            tree,
            has_inline_declaration,
        };
    };
    let Some(root_id) = ctx.interner.lookup(root_rel.as_str()).map(FileId::new) else {
        tree.readable = false;
        return Walked {
            tree,
            has_inline_declaration,
        };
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
        let mut declared: Vec<(String, FileId)> = ctx
            .graph
            .imports(file)
            .filter_map(|edge| {
                let specifier = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0))?;
                (kinds.get(specifier).map(String::as_str) == Some("ModDeclaration"))
                    .then(|| (specifier.to_owned(), edge.to))
            })
            .collect();
        let inline_declared = declared
            .iter()
            .any(|(specifier, _)| specifier.contains(INLINE_PATH_MARKER));
        has_inline_declaration |= inline_declared;
        if fact.annotations.has(&RUST_PATH_OVERRIDE) || inline_declared {
            tree.path_modules = true;
        }
        if skip_inline {
            declared.retain(|(specifier, _)| !specifier.contains(INLINE_PATH_MARKER));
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
    Walked {
        tree,
        has_inline_declaration,
    }
}

type Id = u32;

#[derive(Default)]
struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(*byte)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(value)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type IdMap<K, V> = HashMap<K, V, BuildHasherDefault<IdHasher>>;
type IdSet<K> = HashSet<K, BuildHasherDefault<IdHasher>>;

#[derive(Default)]
struct ItemIndex {
    module_ids: HashMap<PathBuf, Id>,
    modules: Vec<ModuleEntry>,
    name_ids: HashMap<String, Id>,
    names: Vec<String>,
    found: IdMap<(Id, Id, Id), Option<Id>>,
    visited: Visited,
    stack: Vec<Frame>,
    decls: ModDecls,
}

struct ModuleEntry {
    path: PathBuf,
    prepared: Option<Option<Rc<Prepared>>>,
}

struct Prepared {
    items: Vec<ItemDecl>,
    defined: IdSet<Id>,
    reexports: IdMap<Id, Vec<usize>>,
    globs: Vec<usize>,
    targets: RefCell<StepCache>,
}

#[derive(Clone, Copy)]
struct Step {
    module: Id,
    name: Option<Id>,
}

type Visited = IdSet<(Id, Id)>;
type StepCache = IdMap<(Id, Id), Rc<Vec<Step>>>;

impl ItemIndex {
    fn module_id(&mut self, path: &Path) -> Id {
        if let Some(id) = self.module_ids.get(path) {
            return *id;
        }
        let id = self.modules.len() as Id;
        self.modules.push(ModuleEntry {
            path: path.to_path_buf(),
            prepared: None,
        });
        self.module_ids.insert(path.to_path_buf(), id);
        id
    }

    fn name_id(&mut self, name: &str) -> Id {
        if let Some(id) = self.name_ids.get(name) {
            return *id;
        }
        let id = self.names.len() as Id;
        self.names.push(name.to_owned());
        self.name_ids.insert(name.to_owned(), id);
        id
    }
}

struct Locator<'a> {
    resolver: &'a RustResolver,
    scope: Id,
    index: &'a mut ItemIndex,
}

struct Target {
    module: PathBuf,
    name: Option<String>,
}

fn locate_item(
    ctx: &mut ReducerContext<'_>,
    resolver: &RustResolver,
    scope: Id,
    index: &mut ItemIndex,
    from: &Path,
    kind: RustImportKind,
    specifier: &str,
) -> Vec<PathBuf> {
    let mut locator = Locator {
        resolver,
        scope,
        index,
    };
    let crate_root = if kind == RustImportKind::CrateRelative {
        locator.base_module(ctx, from, kind, 0)
    } else {
        None
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for target in locator.targets(ctx, from, kind, specifier) {
        let at_root = target.name.is_some() && Some(&target.module) == crate_root.as_ref();
        let file = match target.name {
            None => Some(target.module),
            Some(name) => locator.find_name(ctx, &target.module, &name),
        };
        let Some(file) = file else {
            continue;
        };
        if at_root && Some(&file) == crate_root.as_ref() {
            continue;
        }
        if !found.contains(&file) {
            found.push(file);
        }
    }
    found
}

impl Locator<'_> {
    fn resolve_source(
        &self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        specifier: &str,
    ) -> Option<PathBuf> {
        match self
            .resolver
            .resolve_with_kind(specifier, from, kind, None, ctx.interner, ctx.vfs)
        {
            Ok(ResolvedModule::Source { path, .. }) => Some(path),
            _ => None,
        }
    }

    fn base_module(
        &self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        lead: usize,
    ) -> Option<PathBuf> {
        match kind {
            RustImportKind::SuperRelative => {
                self.resolve_source(ctx, from, kind, &"super::".repeat(lead))
            }
            RustImportKind::SelfRelative => Some(from.to_path_buf()),
            RustImportKind::CrateRelative => {
                self.resolver.module_file_of_item("", from, kind, ctx.vfs)
            }
            _ => None,
        }
    }

    fn literal_target(
        &self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        segments: &[&str],
        lead: usize,
    ) -> Option<Target> {
        let full = segments.join("::");
        let module = self.resolve_source(ctx, from, kind, &full)?;
        let length = ((lead + 1)..segments.len())
            .find(|end| {
                let prefix = segments[..*end].join("::");
                self.resolve_source(ctx, from, kind, &prefix).as_ref() == Some(&module)
            })
            .unwrap_or(segments.len());
        Some(Target {
            module,
            name: segments.get(length).map(|name| (*name).to_owned()),
        })
    }

    fn tree_target(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        segments: &[&str],
        lead: usize,
    ) -> Option<Target> {
        let start = self.base_module(ctx, from, kind, lead)?;
        let items = &segments[lead..];
        let (module, consumed) = tree_walk(ctx, &mut self.index.decls, &start, items)?;
        Some(Target {
            module,
            name: items.get(consumed).map(|name| (*name).to_owned()),
        })
    }

    fn targets(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        specifier: &str,
    ) -> Vec<Target> {
        let segments: Vec<&str> = if specifier.is_empty() {
            Vec::new()
        } else {
            specifier.split("::").collect()
        };
        let lead = if kind == RustImportKind::SuperRelative {
            segments.iter().take_while(|s| **s == "super").count()
        } else {
            0
        };
        let mut targets: Vec<Target> = Vec::new();
        let literal = if segments.len() > lead {
            self.literal_target(ctx, from, kind, &segments, lead)
        } else {
            None
        };
        let has_literal = literal.is_some();
        targets.extend(literal);
        let walkable = matches!(
            kind,
            RustImportKind::CrateRelative
                | RustImportKind::SuperRelative
                | RustImportKind::SelfRelative
        );
        if walkable {
            if let Some(tree) = self.tree_target(ctx, from, kind, &segments, lead) {
                let differs = targets
                    .iter()
                    .all(|target| target.module != tree.module || target.name != tree.name);
                let deeper = tree.name.as_deref() != segments.get(lead).copied();
                if differs && (!has_literal || deeper) {
                    targets.push(tree);
                }
            }
        }
        targets
    }

    fn prepared(&mut self, ctx: &ReducerContext<'_>, module: Id) -> Option<Rc<Prepared>> {
        if let Some(known) = &self.index.modules[module as usize].prepared {
            return known.clone();
        }
        let source = ctx
            .vfs
            .read_to_string(&self.index.modules[module as usize].path)
            .ok();
        let prepared = source.map(|source| {
            let items = declared_items(&source);
            let mut defined = IdSet::default();
            let mut reexports: IdMap<Id, Vec<usize>> = IdMap::default();
            let mut globs = Vec::new();
            for (position, item) in items.iter().enumerate() {
                match item {
                    ItemDecl::Defined(name) => {
                        defined.insert(self.index.name_id(name));
                    }
                    ItemDecl::Reexport { name, .. } => {
                        let id = self.index.name_id(name);
                        reexports.entry(id).or_default().push(position);
                    }
                    ItemDecl::Glob(_) => globs.push(position),
                }
            }
            Rc::new(Prepared {
                items,
                defined,
                reexports,
                globs,
                targets: RefCell::new(IdMap::default()),
            })
        });
        self.index.modules[module as usize].prepared = Some(prepared.clone());
        prepared
    }

    fn find_name(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        module_file: &Path,
        name: &str,
    ) -> Option<PathBuf> {
        let module = self.index.module_id(module_file);
        let name = self.index.name_id(name);
        if let Some(known) = self.index.found.get(&(self.scope, module, name)) {
            return known.map(|id| self.index.modules[id as usize].path.clone());
        }
        let found = self.find_in(ctx, module, name);
        self.index.found.insert((self.scope, module, name), found);
        found.map(|id| self.index.modules[id as usize].path.clone())
    }

    fn enter(
        &mut self,
        ctx: &ReducerContext<'_>,
        module: Id,
        name: Id,
        visited: &mut Visited,
    ) -> Entered {
        if let Some(Some(known)) = self.index.found.get(&(self.scope, module, name)) {
            return Entered::Done(Some(*known));
        }
        let Some(prepared) = self.prepared(ctx, module) else {
            return Entered::Done(None);
        };
        if prepared.defined.contains(&name) {
            return Entered::Done(Some(module));
        }
        if prepared.globs.is_empty() && !prepared.reexports.contains_key(&name) {
            return Entered::Done(None);
        }
        if !visited.insert((module, name)) {
            return Entered::Done(None);
        }
        Entered::Frame(Frame {
            module,
            name,
            prepared,
            reexport_phase: true,
            position: 0,
            wait: Wait::Idle,
        })
    }

    fn find_in(&mut self, ctx: &mut ReducerContext<'_>, module: Id, name: Id) -> Option<Id> {
        let mut visited = std::mem::take(&mut self.index.visited);
        let mut stack = std::mem::take(&mut self.index.stack);
        visited.clear();
        stack.clear();
        match self.enter(ctx, module, name, &mut visited) {
            Entered::Done(found) => {
                self.index.visited = visited;
                self.index.stack = stack;
                return found;
            }
            Entered::Frame(frame) => stack.push(frame),
        }
        let mut delivered: Option<Option<Id>> = None;
        while let Some(frame) = stack.last_mut() {
            match self.advance(ctx, frame, delivered.take(), &visited) {
                Advance::Done(found) => {
                    stack.pop();
                    delivered = Some(found);
                }
                Advance::Ask(module, name) => match self.enter(ctx, module, name, &mut visited) {
                    Entered::Done(found) => delivered = Some(found),
                    Entered::Frame(child) => stack.push(child),
                },
            }
        }
        self.index.visited = visited;
        self.index.stack = stack;
        delivered.flatten()
    }

    fn advance(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        frame: &mut Frame,
        mut delivered: Option<Option<Id>>,
        visited: &Visited,
    ) -> Advance {
        loop {
            match std::mem::replace(&mut frame.wait, Wait::Idle) {
                Wait::Follow { steps, at } => {
                    let mut at = at;
                    if let Some(result) = delivered.take() {
                        if let Some(found) = result {
                            if let Some(advance) = Self::followed(frame, found, visited) {
                                return advance;
                            }
                            continue;
                        }
                        at += 1;
                    }
                    match steps.get(at).copied() {
                        None => frame.position += 1,
                        Some(Step { module, name: None }) => {
                            if let Some(advance) = Self::followed(frame, module, visited) {
                                return advance;
                            }
                        }
                        Some(Step {
                            module,
                            name: Some(name),
                        }) => {
                            frame.wait = Wait::Follow { steps, at };
                            return Advance::Ask(module, name);
                        }
                    }
                }
                Wait::Glob => {
                    if let Some(Some(found)) = delivered.take() {
                        return Advance::Done(Some(found));
                    }
                    frame.position += 1;
                }
                Wait::Idle => {
                    let list: &[usize] = if frame.reexport_phase {
                        frame
                            .prepared
                            .reexports
                            .get(&frame.name)
                            .map_or(&[][..], Vec::as_slice)
                    } else {
                        &frame.prepared.globs
                    };
                    match list.get(frame.position).copied() {
                        Some(item) => {
                            let steps = self.item_steps(ctx, frame.module, &frame.prepared, item);
                            frame.wait = Wait::Follow { steps, at: 0 };
                        }
                        None if frame.reexport_phase => {
                            frame.reexport_phase = false;
                            frame.position = 0;
                        }
                        None => return Advance::Done(None),
                    }
                }
            }
        }
    }

    fn followed(frame: &mut Frame, found: Id, visited: &Visited) -> Option<Advance> {
        if frame.reexport_phase {
            return Some(Advance::Done(Some(found)));
        }
        if found == frame.module || visited.contains(&(found, frame.name)) {
            frame.position += 1;
            return None;
        }
        frame.wait = Wait::Glob;
        Some(Advance::Ask(found, frame.name))
    }

    fn item_steps(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        module: Id,
        prepared: &Prepared,
        item: usize,
    ) -> Rc<Vec<Step>> {
        if let Some(known) = prepared.targets.borrow().get(&(self.scope, item as Id)) {
            return known.clone();
        }
        let path: &[String] = match &prepared.items[item] {
            ItemDecl::Reexport { path, .. } | ItemDecl::Glob(path) => path,
            ItemDecl::Defined(_) => &[],
        };
        let from = self.index.modules[module as usize].path.clone();
        let steps: Vec<Step> = match path.first().map(String::as_str) {
            None => Vec::new(),
            Some(first) => {
                let (kind, specifier) = match first {
                    "crate" => (RustImportKind::CrateRelative, path[1..].join("::")),
                    "self" => (RustImportKind::SelfRelative, path[1..].join("::")),
                    "super" => (RustImportKind::SuperRelative, path[1..].join("::")),
                    _ => (RustImportKind::SelfRelative, path.join("::")),
                };
                self.targets(ctx, &from, kind, &specifier)
                    .into_iter()
                    .map(|target| Step {
                        module: self.index.module_id(&target.module),
                        name: target.name.map(|name| self.index.name_id(&name)),
                    })
                    .collect()
            }
        };
        let steps = Rc::new(steps);
        prepared
            .targets
            .borrow_mut()
            .insert((self.scope, item as Id), steps.clone());
        steps
    }
}

enum Entered {
    Done(Option<Id>),
    Frame(Frame),
}

enum Advance {
    Done(Option<Id>),
    Ask(Id, Id),
}

enum Wait {
    Idle,
    Follow { steps: Rc<Vec<Step>>, at: usize },
    Glob,
}

struct Frame {
    module: Id,
    name: Id,
    prepared: Rc<Prepared>,
    reexport_phase: bool,
    position: usize,
    wait: Wait,
}

type ModDecls = HashMap<FileId, Rc<HashMap<String, FileId>>>;

fn mod_decls(
    ctx: &ReducerContext<'_>,
    cache: &mut ModDecls,
    file: FileId,
) -> Option<Rc<HashMap<String, FileId>>> {
    if let Some(known) = cache.get(&file) {
        return Some(known.clone());
    }
    let kinds: HashMap<String, String> = ctx
        .facts
        .get(file)?
        .annotations
        .get(&RUST_KIND)
        .unwrap_or_default();
    let mut decls: HashMap<String, FileId> = HashMap::new();
    for edge in ctx
        .graph
        .imports(file)
        .filter(|edge| edge.kind == EdgeKind::Resolved)
    {
        let Some(raw) = edge.raw_specifier.and_then(|id| ctx.interner.get(id.0)) else {
            continue;
        };
        if kinds.get(raw).map(String::as_str) == Some("ModDeclaration") {
            decls.entry(raw.to_owned()).or_insert(edge.to);
        }
    }
    let decls = Rc::new(decls);
    cache.insert(file, decls.clone());
    Some(decls)
}

fn tree_walk(
    ctx: &ReducerContext<'_>,
    cache: &mut ModDecls,
    start: &Path,
    segments: &[&str],
) -> Option<(PathBuf, usize)> {
    let root_rel = RootRelativePath::from_absolute(&normalize_path(start), ctx.root)?;
    let mut current = ctx.interner.lookup(root_rel.as_str()).map(FileId::new)?;
    let mut consumed = 0;
    while consumed < segments.len() {
        let decls = mod_decls(ctx, cache, current)?;
        let next = (consumed + 1..=segments.len()).rev().find_map(|end| {
            let path = segments[consumed..end].join("::");
            decls
                .get(&path)
                .or_else(|| decls.get(&format!("mod {path}")))
                .map(|to| (end, *to))
        });
        let Some((end, to)) = next else {
            break;
        };
        current = to;
        consumed = end;
    }
    let path = ctx.interner.get(current.0)?;
    Some((ctx.root.join(path), consumed))
}

fn resolver_of(
    ctx: &ReducerContext<'_>,
    owners: &Crates<'_>,
    crate_info: &CrateInfo,
) -> (RustResolver, HashMap<String, PathBuf>) {
    let mut crates = workspace_crates_of(ctx.topology, ctx.root, crate_info);
    for (name, dir) in workspace_crates_of(owners.member_topology, ctx.root, crate_info) {
        crates.entry(name).or_insert(dir);
    }
    let resolver = RustResolver::new(
        crate_info.crate_root.clone(),
        crate_info.crate_src_dir.clone(),
        crates.clone(),
        DepScope::Prod,
    )
    .with_target_roots(crate_info.target_roots.clone())
    .with_lib_entries(owners.lib_entries.clone());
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
            let name = name.strip_prefix("r#").unwrap_or(name);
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
