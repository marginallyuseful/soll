//! `RustPathEdgeReducer` adds import edges for the Rust paths that a file names without a `use`.

use std::collections::HashMap;
use std::path::PathBuf;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{FileCategory, FileId, Language};
use soll_facts::custom::rust_path_refs::RUST_PATH_REFS;
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::types::ResolvedModule;

use crate::reducer::builtins::rust::{workspace_crates_of, CrateInfo, CrateMap, RustReducer};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// Adds the import edges of the Rust paths that a file names without a `use`.
#[derive(Debug, Default)]
pub struct RustPathEdgeReducer {
    owners: RustReducer,
}

impl RustPathEdgeReducer {
    /// Creates a new `RustPathEdgeReducer`.
    pub fn new() -> Self {
        Self::default()
    }
}

struct Pending {
    from: FileId,
    from_rel: RootRelativePath,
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
                    from_rel: fact.path.clone(),
                    refs,
                })
            })
            .collect();
        pending.sort_by(|left, right| left.from_rel.as_str().cmp(right.from_rel.as_str()));
        if !pending.is_empty() {
            let crate_map = CrateMap::build(ctx.root, ctx.topology, ctx.vfs);
            let mut resolvers: HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)> =
                HashMap::new();
            for item in &pending {
                add_edges(ctx, &self.owners, &crate_map, &mut resolvers, item);
            }
        }
        drop_annotations(ctx);
    }
}

fn add_edges(
    ctx: &mut ReducerContext<'_>,
    owners: &RustReducer,
    crate_map: &CrateMap,
    resolvers: &mut HashMap<PathBuf, (RustResolver, HashMap<String, PathBuf>)>,
    item: &Pending,
) {
    let from_abs = ctx.root.join(item.from_rel.as_str());
    let Some(crate_info) = owners.owning_crate(crate_map, &item.from_rel, &from_abs, ctx) else {
        return;
    };
    let (resolver, crates) = resolvers
        .entry(crate_info.crate_root.clone())
        .or_insert_with(|| resolver_of(ctx, &crate_info));
    let mut targets: Vec<FileId> = Vec::new();
    for (path, kind) in &item.refs {
        let Some((kind, specifier)) = classify(path, kind, crates) else {
            continue;
        };
        let Ok(ResolvedModule::Source { path, .. }) =
            resolver.resolve_with_kind(specifier, &from_abs, kind, None, ctx.interner, ctx.vfs)
        else {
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

fn resolver_of(
    ctx: &ReducerContext<'_>,
    crate_info: &CrateInfo,
) -> (RustResolver, HashMap<String, PathBuf>) {
    let crates = workspace_crates_of(ctx.topology, ctx.root, crate_info);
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
