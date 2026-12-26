use std::collections::{HashMap, HashSet};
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
    items: &mut ItemIndex,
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
    for (path, kind) in &item.refs {
        let resolved: Vec<PathBuf> = if kind == BIN_EXE_KIND {
            bin_target_root(ctx, &from_abs, path).into_iter().collect()
        } else if kind == USE_KIND {
            used_module_files(ctx, crate_info, path, &from_abs, resolver, trees)
        } else if let Some(plain) = kind.strip_prefix(MACRO_KIND_PREFIX) {
            classify(path, plain, crates)
                .map(|(kind, specifier)| {
                    locate_item(ctx, resolver, items, &from_abs, kind, specifier)
                })
                .unwrap_or_default()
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
    let (file, consumed) = tree_walk(ctx, root_file, segments)?;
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

#[derive(Default)]
struct ItemIndex {
    declared: HashMap<PathBuf, Option<Rc<Vec<ItemDecl>>>>,
    found: HashMap<(PathBuf, String), Option<PathBuf>>,
}

type Visited = HashSet<(PathBuf, String)>;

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
                self.resolver
                    .module_file_of_item("", from, kind, ctx.vfs)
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
        &self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        kind: RustImportKind,
        segments: &[&str],
        lead: usize,
    ) -> Option<Target> {
        let start = self.base_module(ctx, from, kind, lead)?;
        let items = &segments[lead..];
        let (module, consumed) = tree_walk(ctx, &start, items)?;
        Some(Target {
            module,
            name: items.get(consumed).map(|name| (*name).to_owned()),
        })
    }

    fn targets(
        &self,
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

    fn items(
        &mut self,
        ctx: &ReducerContext<'_>,
        module_file: &Path,
    ) -> Option<Rc<Vec<ItemDecl>>> {
        self.index
            .declared
            .entry(module_file.to_path_buf())
            .or_insert_with(|| {
                let source = ctx.vfs.read_to_string(module_file).ok()?;
                Some(Rc::new(declared_items(&source)))
            })
            .clone()
    }

    fn find_name(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        module_file: &Path,
        name: &str,
    ) -> Option<PathBuf> {
        let key = (module_file.to_path_buf(), name.to_owned());
        if let Some(known) = self.index.found.get(&key) {
            return known.clone();
        }
        let mut visited = Visited::new();
        let found = self.find_in(ctx, module_file, name, &mut visited);
        self.index.found.insert(key, found.clone());
        found
    }

    fn find_in(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        module_file: &Path,
        name: &str,
        visited: &mut Visited,
    ) -> Option<PathBuf> {
        let key = (module_file.to_path_buf(), name.to_owned());
        if let Some(Some(known)) = self.index.found.get(&key) {
            return Some(known.clone());
        }
        if !visited.insert(key) {
            return None;
        }
        let declared = self.items(ctx, module_file)?;
        if declared
            .iter()
            .any(|item| matches!(item, ItemDecl::Defined(defined) if defined == name))
        {
            return Some(module_file.to_path_buf());
        }
        for item in declared.iter() {
            if let ItemDecl::Reexport {
                name: exported,
                path,
            } = item
            {
                if exported == name {
                    if let Some(found) = self.follow(ctx, module_file, path, visited) {
                        return Some(found);
                    }
                }
            }
        }
        for item in declared.iter() {
            if let ItemDecl::Glob(path) = item {
                let Some(next) = self.follow(ctx, module_file, path, visited) else {
                    continue;
                };
                if next == module_file {
                    continue;
                }
                if let Some(found) = self.find_in(ctx, &next, name, visited) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn follow(
        &mut self,
        ctx: &mut ReducerContext<'_>,
        from: &Path,
        path: &[String],
        visited: &mut Visited,
    ) -> Option<PathBuf> {
        let (kind, specifier) = match path.first().map(String::as_str)? {
            "crate" => (RustImportKind::CrateRelative, path[1..].join("::")),
            "self" => (RustImportKind::SelfRelative, path[1..].join("::")),
            "super" => (RustImportKind::SuperRelative, path[1..].join("::")),
            _ => (RustImportKind::SelfRelative, path.join("::")),
        };
        for target in self.targets(ctx, from, kind, &specifier) {
            let found = match target.name {
                None => Some(target.module),
                Some(name) => self.find_in(ctx, &target.module, &name, visited),
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

fn tree_walk(
    ctx: &ReducerContext<'_>,
    start: &Path,
    segments: &[&str],
) -> Option<(PathBuf, usize)> {
    let root_rel = RootRelativePath::from_absolute(&normalize_path(start), ctx.root)?;
    let mut current = ctx.interner.lookup(root_rel.as_str()).map(FileId::new)?;
    let mut consumed = 0;
    while consumed < segments.len() {
        let kinds: HashMap<String, String> = ctx
            .facts
            .get(current)?
            .annotations
            .get(&RUST_KIND)
            .unwrap_or_default();
        let next = (consumed + 1..=segments.len()).rev().find_map(|end| {
            let path = segments[consumed..end].join("::");
            [path.clone(), format!("mod {path}")]
                .into_iter()
                .filter(|name| kinds.get(name).map(String::as_str) == Some("ModDeclaration"))
                .find_map(|name| {
                    ctx.graph
                        .imports(current)
                        .filter(|edge| edge.kind == EdgeKind::Resolved)
                        .find(|edge| {
                            edge.raw_specifier
                                .and_then(|id| ctx.interner.get(id.0))
                                .is_some_and(|raw| raw == name)
                        })
                        .map(|edge| (end, edge.to))
                })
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
