use std::cell::RefCell;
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
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, TargetKind};
use soll_resolver::rust::{DepScope, LibEntries, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{
    standalone_crate_info, topology_with_member_packages, workspace_crates_of, CrateInfo, CrateMap,
    RUST_KIND,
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
                refs.extend(unresolved_crate_uses(ctx, fact));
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
            let lib_entries = LibEntries::default();
            let package_dirs = RefCell::new(HashMap::new());
            let standalone = RefCell::new(HashMap::new());
            let bin_targets = RefCell::new(HashMap::new());
            let mut resolvers: HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)> =
                HashMap::new();
            let mut trees: HashMap<PathBuf, ModuleTree> = HashMap::new();
            let mut items = ItemIndex::default();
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
                    },
                    &mut resolvers,
                    &mut trees,
                    &mut items,
                    item,
                );
            }
        }
        drop_annotations(ctx);
    }
}

fn unresolved_crate_uses(ctx: &ReducerContext<'_>, fact: &FileFact) -> Vec<(String, String)> {
    let kinds: HashMap<String, String> = fact.annotations.get(&RUST_KIND).unwrap_or_default();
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
    lib_entries: &'a LibEntries,
    package_dirs: &'a RefCell<HashMap<PathBuf, Option<PathBuf>>>,
    standalone: &'a RefCell<HashMap<PathBuf, Option<Arc<CrateInfo>>>>,
    bin_targets: &'a RefCell<HashMap<PathBuf, Rc<Vec<(String, PathBuf)>>>>,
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

fn add_edges(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    resolvers: &mut HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)>,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    items: &mut ItemIndex,
    item: &Pending,
) {
    let from_abs = ctx.root.join(&item.from_rel);
    for crate_info in owning_crates(ctx, owners, &from_abs, &item.from_rel) {
        add_edges_of(
            ctx,
            owners,
            resolvers,
            trees,
            items,
            item,
            &from_abs,
            &crate_info,
        );
    }
}

fn add_edges_of(
    ctx: &mut ReducerContext<'_>,
    owners: &Crates<'_>,
    resolvers: &mut HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)>,
    trees: &mut HashMap<PathBuf, ModuleTree>,
    items: &mut ItemIndex,
    item: &Pending,
    from_abs: &Path,
    crate_info: &CrateInfo,
) {
    let (resolver, crates) = resolvers
        .entry(crate_info.crate_root.clone())
        .or_insert_with(|| resolver_of(ctx, owners, crate_info));
    let mut targets: Vec<FileId> = Vec::new();
    for (path, kind) in &item.refs {
        let mut resolved: Vec<PathBuf> = if kind == BIN_EXE_KIND {
            owners
                .bin_target_root(ctx, from_abs, path)
                .into_iter()
                .collect()
        } else if kind == USE_KIND {
            used_module_files(ctx, crate_info, path, from_abs, resolver, trees)
        } else if let Some(plain) = kind.strip_prefix(MACRO_KIND_PREFIX) {
            let mut found = classify(path, plain, crates)
                .map(|(kind, specifier)| {
                    locate_item(ctx, resolver, items, from_abs, kind, specifier)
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
                    if !found.contains(&file) {
                        found.push(file);
                    }
                }
            }
            found
        } else {
            plain_reference(
                ctx,
                crate_info,
                resolver,
                trees,
                crates,
                from_abs,
                (path, kind),
            )
        };
        if kind == "ExternCrate" {
            resolved.extend(aliased_crate_entry(ctx, owners, crate_info, path, from_abs));
        }
        for path in resolved {
            let Some(rel) = RootRelativePath::from_absolute(&normalize_path(&path), ctx.root)
            else {
                continue;
            };
            let to = FileId::from_root_relative(&rel, ctx.interner);
            if to != item.from && ctx.graph.node(to).is_some() && !targets.contains(&to) {
                targets.push(to);
            }
        }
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

fn used_module_files(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
    path: &str,
    from_abs: &Path,
    resolver: &RustResolver,
    trees: &mut HashMap<PathBuf, ModuleTree>,
) -> Vec<PathBuf> {
    let Some(specifier) = path.strip_prefix("crate::") else {
        return Vec::new();
    };
    let segments: Vec<&str> = specifier.split("::").collect();
    let kind = RustImportKind::CrateRelative;
    item_owners(ctx, crate_info, specifier, from_abs, kind, resolver, trees)
        .iter()
        .filter_map(|root| module_file_of_path(ctx, root, &segments))
        .collect()
}

fn module_file_of_path(
    ctx: &ReducerContext<'_>,
    root_file: &Path,
    segments: &[&str],
) -> Option<PathBuf> {
    let (file, consumed) = tree_walk(ctx, &mut ModDecls::new(), root_file, segments)?;
    (consumed > 0).then_some(file)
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
    found: IdMap<(Id, Id), Option<Id>>,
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
    targets: RefCell<IdMap<usize, Rc<Vec<Step>>>>,
}

#[derive(Clone, Copy)]
struct Step {
    module: Id,
    name: Option<Id>,
}

type Visited = IdSet<(Id, Id)>;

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
    index: &'a mut ItemIndex,
}

struct Target {
    module: PathBuf,
    name: Option<String>,
}

fn locate_item(
    ctx: &mut ReducerContext<'_>,
    resolver: &RustResolver,
    index: &mut ItemIndex,
    from: &Path,
    kind: RustImportKind,
    specifier: &str,
) -> Vec<PathBuf> {
    let mut locator = Locator { resolver, index };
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
        if let Some(known) = self.index.found.get(&(module, name)) {
            return known.map(|id| self.index.modules[id as usize].path.clone());
        }
        let found = self.find_in(ctx, module, name);
        self.index.found.insert((module, name), found);
        found.map(|id| self.index.modules[id as usize].path.clone())
    }

    fn enter(
        &mut self,
        ctx: &ReducerContext<'_>,
        module: Id,
        name: Id,
        visited: &mut Visited,
    ) -> Entered {
        if let Some(Some(known)) = self.index.found.get(&(module, name)) {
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
        if let Some(known) = prepared.targets.borrow().get(&item) {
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
        prepared.targets.borrow_mut().insert(item, steps.clone());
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
