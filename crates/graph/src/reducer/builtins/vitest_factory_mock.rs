use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use soll_core::path::RootRelativePath;
use soll_core::{AnnotationKey, FileId, TypeTag};
use soll_facts::custom::vitest_config::{VITEST_CONFIG, VITEST_WORKSPACE};
use soll_facts::custom::vitest_mock::{FactoryDoMock, VitestMockSites, VITEST_MOCK_SITES};
use soll_parser::types::ExportKind;

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, ImportGraph};

pub const EXCLUDED_EDGES: AnnotationKey<Vec<ExcludedEdge>> =
    AnnotationKey::new("excluded_edges", TypeTag::VecExcludedEdge);

pub const VITEST_FACTORY_MOCK_REASON: &str = "vitest-factory-mock";

const MANUAL_MOCK_DIRECTORY: &str = "__mocks__";

const MANUAL_MOCK_EXTENSIONS: [&str; 8] = ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs"];

const TEST_FILE_MARKERS: [&str; 2] = [".test.", ".spec."];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ExcludedEdge {
    pub to: String,
    pub specifier: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct VitestFactoryMockReducer;

impl VitestFactoryMockReducer {
    pub fn new() -> Self {
        Self
    }
}

impl GraphReducer for VitestFactoryMockReducer {
    fn name(&self) -> &str {
        "VitestFactoryMock"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let mut files: Vec<(FileId, String, VitestMockSites, Vec<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_, fact)| {
                let sites = fact.annotations.get(&VITEST_MOCK_SITES)?;
                let reexports = fact
                    .parsed
                    .exports
                    .iter()
                    .filter_map(|export| match &export.kind {
                        ExportKind::ReExportNamed { source }
                        | ExportKind::ReExportWildcard { source }
                        | ExportKind::ReExportNamespace { source, .. } => {
                            Some(source.resolve(ctx.interner).to_owned())
                        }
                        ExportKind::Named | ExportKind::Default => None,
                    })
                    .collect();
                Some((
                    fact.file_id,
                    fact.path.as_str().to_owned(),
                    sites,
                    reexports,
                ))
            })
            .collect();
        files.sort_unstable_by(|left, right| left.1.cmp(&right.1));

        for (file_id, ..) in &files {
            if let Some(node) = ctx.graph.node_mut(*file_id) {
                node.annotations.remove(&VITEST_MOCK_SITES);
            }
        }

        let enabled = ctx
            .config
            .is_none_or(|config| config.analysis.vitest_factory_mock_exclusion);
        if !enabled || files.is_empty() {
            return;
        }

        let configs = vitest_configs(ctx);
        let setup_modules = reachable_from(ctx.graph, &configs);

        for (file_id, path, sites, reexports) in &files {
            let targets = SpecifierTargets::of(ctx, *file_id);
            add_manual_mock_edges(ctx, *file_id, sites, &targets);

            let is_test = !setup_modules.contains(file_id)
                && (has_test_file_name(path)
                    || ctx
                        .graph
                        .imports(*file_id)
                        .any(|edge| configs.contains(&edge.to)));
            if !is_test {
                continue;
            }

            let mut excluded: Vec<ExcludedEdge> = Vec::new();
            for (target, specifier) in excluded_targets(sites, reexports, &targets) {
                if ctx.graph.remove_runtime_edges(*file_id, target) == 0 {
                    continue;
                }
                if let Some(node) = ctx.graph.node(target) {
                    excluded.push(ExcludedEdge {
                        to: node.path.as_str().to_owned(),
                        specifier,
                        reason: VITEST_FACTORY_MOCK_REASON.to_owned(),
                    });
                }
            }
            excluded.sort_unstable();
            if excluded.is_empty() {
                continue;
            }
            if let Some(node) = ctx.graph.node_mut(*file_id) {
                node.annotations.set(&EXCLUDED_EDGES, &excluded);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    File(FileId),
    Unknown,
    NotAFile,
}

struct SpecifierTargets {
    by_specifier: FxHashMap<String, Target>,
}

impl SpecifierTargets {
    fn of(ctx: &ReducerContext<'_>, file_id: FileId) -> Self {
        let mut by_specifier: FxHashMap<String, Target> = FxHashMap::default();
        for edge in ctx.graph.imports(file_id) {
            let Some(specifier) = edge.raw_specifier else {
                continue;
            };
            let target = if edge.kind == EdgeKind::Unresolved {
                Target::Unknown
            } else {
                Target::File(edge.to)
            };
            by_specifier
                .entry(specifier.resolve(ctx.interner).to_owned())
                .and_modify(|known| {
                    if *known != target {
                        *known = Target::Unknown;
                    }
                })
                .or_insert(target);
        }
        Self { by_specifier }
    }

    fn get(&self, specifier: &str) -> Target {
        self.by_specifier
            .get(specifier)
            .copied()
            .unwrap_or(Target::NotAFile)
    }

    fn file(&self, specifier: &str) -> Option<FileId> {
        match self.get(specifier) {
            Target::File(file_id) => Some(file_id),
            Target::Unknown | Target::NotAFile => None,
        }
    }

    fn can_be(&self, specifiers: &[String], target: FileId) -> bool {
        specifiers
            .iter()
            .any(|specifier| match self.get(specifier) {
                Target::File(file_id) => file_id == target,
                Target::Unknown => true,
                Target::NotAFile => false,
            })
    }

    fn is(&self, specifiers: &[String], target: FileId) -> bool {
        specifiers
            .iter()
            .any(|specifier| self.file(specifier) == Some(target))
    }
}

fn excluded_targets(
    sites: &VitestMockSites,
    reexports: &[String],
    targets: &SpecifierTargets,
) -> Vec<(FileId, String)> {
    let loads_original = |target: FileId| {
        targets.can_be(&sites.loads_original, target) || targets.can_be(reexports, target)
    };
    let mocks = sites
        .factory_mocks
        .iter()
        .filter_map(|specifier| Some((targets.file(specifier)?, specifier)))
        .filter(|(target, _)| {
            targets.is(&sites.static_imports, *target)
                || targets.is(&sites.dynamic_imports, *target)
        });
    let do_mocks = sites
        .factory_do_mocks
        .iter()
        .filter_map(|do_mock| Some((targets.file(&do_mock.specifier)?, do_mock)))
        .filter(|(target, do_mock)| do_mock_never_loads_original(sites, do_mock, targets, *target))
        .map(|(target, do_mock)| (target, &do_mock.specifier));
    let mut excluded: Vec<(FileId, String)> = Vec::new();
    for (target, specifier) in mocks.chain(do_mocks) {
        if !loads_original(target) && excluded.iter().all(|(known, _)| *known != target) {
            excluded.push((target, specifier.clone()));
        }
    }
    excluded
}

fn do_mock_never_loads_original(
    sites: &VitestMockSites,
    do_mock: &FactoryDoMock,
    targets: &SpecifierTargets,
    target: FileId,
) -> bool {
    !targets.can_be(&sites.static_imports, target)
        && !targets.can_be(&do_mock.earlier_dynamic_imports, target)
}

fn add_manual_mock_edges(
    ctx: &mut ReducerContext<'_>,
    file_id: FileId,
    sites: &VitestMockSites,
    targets: &SpecifierTargets,
) {
    for specifier in &sites.automocks {
        let Some(module) = targets.file(specifier) else {
            continue;
        };
        let Some(module_path) = ctx.graph.node(module).map(|node| node.path.clone()) else {
            continue;
        };
        let Some(manual_mock) = manual_mock_file(ctx, &module_path) else {
            continue;
        };
        if ctx
            .graph
            .imports(file_id)
            .any(|edge| edge.to == manual_mock)
        {
            continue;
        }
        ctx.graph.add_edge(FileEdge {
            from: file_id,
            to: manual_mock,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }
}

fn manual_mock_file(ctx: &mut ReducerContext<'_>, module: &RootRelativePath) -> Option<FileId> {
    let module = module.as_str();
    let (directory, file_name) = match module.rsplit_once('/') {
        Some((directory, file_name)) => (format!("{directory}/"), file_name),
        None => (String::new(), module),
    };
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    let same_name = std::iter::once(file_name.to_owned());
    let other_extensions = MANUAL_MOCK_EXTENSIONS
        .iter()
        .map(|extension| format!("{stem}.{extension}"));
    same_name
        .chain(other_extensions)
        .map(|name| format!("{directory}{MANUAL_MOCK_DIRECTORY}/{name}"))
        .filter(|candidate| ctx.file_set.is_none_or(|files| files.contains(candidate)))
        .map(|candidate| FileId::new(ctx.interner.intern(&candidate)))
        .find(|candidate| ctx.graph.node(*candidate).is_some())
}

fn vitest_configs(ctx: &ReducerContext<'_>) -> FxHashSet<FileId> {
    ctx.facts
        .iter()
        .filter(|(_, fact)| {
            fact.annotations.has(&VITEST_CONFIG) || fact.annotations.has(&VITEST_WORKSPACE)
        })
        .map(|(_, fact)| fact.file_id)
        .collect()
}

fn reachable_from(graph: &ImportGraph, roots: &FxHashSet<FileId>) -> FxHashSet<FileId> {
    let mut reached: FxHashSet<FileId> = FxHashSet::default();
    let mut pending: Vec<FileId> = roots.iter().copied().collect();
    while let Some(current) = pending.pop() {
        for edge in graph.imports(current) {
            if !roots.contains(&edge.to) && reached.insert(edge.to) {
                pending.push(edge.to);
            }
        }
    }
    reached
}

fn has_test_file_name(path: &str) -> bool {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    TEST_FILE_MARKERS
        .iter()
        .any(|marker| file_name.contains(marker))
}
