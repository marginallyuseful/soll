use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{FileCategory, FileId, Language, WorkspaceTopology};
use soll_discovery::cargo::build_cargo_crate_map;
use soll_facts::custom::rust_path_refs::{BIN_EXE_KIND, BIN_EXE_PREFIX, RUST_PATH_REFS};
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, TargetKind};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{
    topology_with_member_packages, workspace_crates_of, CrateInfo, CrateMap,
};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

#[derive(Debug, Default)]
pub struct RustPathEdgeReducer;

impl RustPathEdgeReducer {
    pub fn new() -> Self {
        Self
    }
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
                let refs: HashMap<String, String> = fact.annotations.get(&RUST_PATH_REFS)?;
                let mut refs: Vec<(String, String)> = refs.into_iter().collect();
                refs.sort();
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
            for item in &pending {
                add_edges(
                    ctx,
                    &Crates {
                        maps: [&crate_map, &member_map],
                        member_topology: &member_topology,
                    },
                    &mut resolvers,
                    item,
                );
            }
        }
        drop_annotations(ctx);
    }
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
        let resolved = if kind == BIN_EXE_KIND {
            bin_target_root(ctx, &from_abs, path)
        } else {
            classify(path, kind, crates).and_then(|(kind, specifier)| {
                match resolver.resolve_with_kind(
                    specifier,
                    &from_abs,
                    kind,
                    None,
                    ctx.interner,
                    ctx.vfs,
                ) {
                    Ok(ResolvedModule::Source { path, .. }) => Some(path),
                    _ => None,
                }
            })
        };
        let Some(path) = resolved else {
            continue;
        };
        let Some(rel) = RootRelativePath::from_absolute(&normalize_path(&path), ctx.root) else {
            continue;
        };
        let to = FileId::from_root_relative(&rel, ctx.interner);
        if to != item.from && ctx.graph.node(to).is_some() && !targets.contains(&to) {
            targets.push(to);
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
        .filter(|node| node.annotations.has(&RUST_PATH_REFS))
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&RUST_PATH_REFS);
        }
    }
}
