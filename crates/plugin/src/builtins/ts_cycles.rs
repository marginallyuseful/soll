use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use soll_core::category::{FileCategory, Language};
use soll_core::plugin_config::{PluginConfig, PluginEntry};
use soll_facts::custom::traits::FactCollector;
use soll_graph::cycles::detect_cycles;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::types::{EdgeKind, FileEdge, ImportGraph};

use super::cycle_baseline::read_baseline;
use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

/// The plugin name in `soll.toml` and in `soll check`.
pub const PLUGIN_NAME: &str = "ts-cycles";

const BASELINE_FILE: &str = "ts-cycles.baseline.json";

type Cycle = BTreeSet<String>;

/// A cycle that the baseline does not allow, with the files that the baseline does not know.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StaleCycle {
    cycle: Cycle,
    new_files: Cycle,
}

/// Output of `soll check ts-cycles`.
///
/// `stale` has each cycle that is not inside one baseline cycle. `removable` has each baseline
/// cycle that is not a current cycle, so a cycle that went away or shrank.
#[derive(Debug, Serialize)]
struct CycleReport {
    cycles: Vec<Cycle>,
    stale: Vec<StaleCycle>,
    removable: Vec<Cycle>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    paths: Vec<String>,
}

/// Reports the import cycles of script files (ts, tsx, js, jsx, mts, cts, mjs, cjs).
/// An edge counts when it comes from a static import, a type-only import or a re-export.
/// An edge from a dynamic `import()` does not count.
/// With `paths` in `[plugins.ts-cycles]`, a cycle counts when all of its files match a glob.
/// The baseline is `ts-cycles.baseline.json` at the repository root: a list of cycles, each a list of paths.
#[derive(Debug, Default)]
pub struct TsCyclesPlugin {
    scope: Option<GlobSet>,
}

impl TsCyclesPlugin {
    /// Creates the plugin with the whole graph in scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// Restricts the check to the files that match one of `paths`.
    /// In a glob, `*` does not match `/` and `**` matches any number of directories.
    pub fn with_scope(paths: &[String]) -> Result<Self, String> {
        let mut builder = GlobSetBuilder::new();
        for path in paths {
            let glob = GlobBuilder::new(path)
                .literal_separator(true)
                .build()
                .map_err(|error| format!("paths '{path}': {error}"))?;
            builder.add(glob);
        }
        let scope = builder.build().map_err(|error| error.to_string())?;
        Ok(Self { scope: Some(scope) })
    }

    /// Reads `[plugins.ts-cycles]`. Returns `None` when the section has no settings.
    pub fn from_plugin_config(config: &PluginConfig) -> Result<Option<Self>, String> {
        match config.plugins.get(PLUGIN_NAME) {
            Some(PluginEntry::Opaque(value)) => {
                let raw: RawConfig = value
                    .clone()
                    .try_into()
                    .map_err(|error| format!("{error}"))?;
                Self::with_scope(&raw.paths).map(Some)
            }
            Some(PluginEntry::Features(features)) if !features.is_empty() => Err(format!(
                "unknown key '{}'",
                features.keys().next().map(String::as_str).unwrap_or("")
            )),
            Some(PluginEntry::Enabled(_)) | Some(PluginEntry::Features(_)) | None => Ok(None),
        }
    }

    fn contains(&self, path: &str) -> bool {
        match &self.scope {
            Some(scope) => scope.is_match(path),
            None => true,
        }
    }
}

impl Plugin for TsCyclesPlugin {
    fn name(&self) -> &str {
        PLUGIN_NAME
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        self.try_affected_projection(ctx).ok().flatten()
    }

    fn try_affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        let baseline = read_baseline(ctx.root, BASELINE_FILE)?;
        let cycles = self.script_import_cycles(ctx.graph);
        Ok(Some(Box::new(CycleReport::compare(cycles, &baseline))))
    }
}

impl CycleReport {
    fn compare(cycles: Vec<Cycle>, baseline: &[Cycle]) -> Self {
        let baselined_files: BTreeSet<&String> = baseline.iter().flatten().collect();
        let stale = cycles
            .iter()
            .filter(|cycle| !baseline.iter().any(|allowed| cycle.is_subset(allowed)))
            .map(|cycle| StaleCycle {
                cycle: cycle.clone(),
                new_files: cycle
                    .iter()
                    .filter(|file| !baselined_files.contains(file))
                    .cloned()
                    .collect(),
            })
            .collect();
        let removable: BTreeSet<Cycle> = baseline
            .iter()
            .filter(|allowed| !cycles.contains(allowed))
            .cloned()
            .collect();
        Self {
            cycles,
            stale,
            removable: removable.into_iter().collect(),
        }
    }
}

impl TsCyclesPlugin {
    fn script_import_cycles(&self, graph: &ImportGraph) -> Vec<Cycle> {
        let script_graph = self.script_import_graph(graph);
        let cycles: BTreeSet<Cycle> = detect_cycles(&script_graph)
            .into_iter()
            .map(|cycle| {
                cycle
                    .path
                    .iter()
                    .filter_map(|file| script_graph.node(*file))
                    .map(|node| node.path.as_str().to_owned())
                    .collect()
            })
            .collect();
        cycles.into_iter().collect()
    }

    fn script_import_graph(&self, graph: &ImportGraph) -> ImportGraph {
        let mut script_graph = ImportGraph::new();
        let scoped_nodes = || {
            graph.nodes_by_path().filter(|node| {
                is_script_file(node.path.as_str()) && self.contains(node.path.as_str())
            })
        };
        for node in scoped_nodes() {
            script_graph.add_node(node.clone());
        }
        for node in scoped_nodes() {
            for edge in graph
                .imports(node.file_id)
                .filter(|edge| self.is_import_between_scoped_files(graph, edge))
            {
                script_graph.add_edge(edge.clone());
            }
        }
        script_graph
    }

    fn is_import_between_scoped_files(&self, graph: &ImportGraph, edge: &FileEdge) -> bool {
        let is_import_statement = edge.raw_specifier.is_some();
        let is_loaded_at_start = edge.kind != EdgeKind::Dynamic;
        let targets_scoped_file = graph.node(edge.to).is_some_and(|node| {
            is_script_file(node.path.as_str()) && self.contains(node.path.as_str())
        });
        is_import_statement && is_loaded_at_start && targets_scoped_file
    }
}

fn is_script_file(path: &str) -> bool {
    matches!(
        FileCategory::from_path(Path::new(path)),
        FileCategory::Source(
            Language::TypeScript
                | Language::TypeScriptReact
                | Language::JavaScript
                | Language::JavaScriptReact
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::{Annotations, FileId, Interner, ModuleSpecifier, RootRelativePath};
    use soll_graph::types::FileNode;

    #[derive(Clone, Copy)]
    struct TestEdge {
        from: &'static str,
        to: &'static str,
        kind: EdgeKind,
        is_type_only: bool,
        is_import_statement: bool,
    }

    fn import(from: &'static str, to: &'static str) -> TestEdge {
        TestEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            is_import_statement: true,
        }
    }

    fn file_id(interner: &mut Interner, path: &str) -> FileId {
        FileId::new(interner.intern(path))
    }

    fn graph_of(edges: &[TestEdge]) -> ImportGraph {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        for edge in edges {
            for path in [edge.from, edge.to] {
                graph.add_node(FileNode {
                    file_id: file_id(&mut interner, path),
                    path: RootRelativePath::new(path),
                    annotations: Annotations::new(),
                });
            }
            let raw_specifier = edge
                .is_import_statement
                .then(|| ModuleSpecifier::new(interner.intern(edge.to)));
            graph.add_edge(FileEdge {
                from: file_id(&mut interner, edge.from),
                to: file_id(&mut interner, edge.to),
                kind: edge.kind,
                is_type_only: edge.is_type_only,
                symbol_flow: None,
                raw_specifier,
            });
        }
        graph
    }

    fn cycles_of(edges: &[TestEdge]) -> Vec<Cycle> {
        TsCyclesPlugin::new().script_import_cycles(&graph_of(edges))
    }

    fn scoped_cycles_of(paths: &[&str], edges: &[TestEdge]) -> Vec<Cycle> {
        let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        TsCyclesPlugin::with_scope(&paths)
            .expect("valid globs")
            .script_import_cycles(&graph_of(edges))
    }

    fn cycle(files: &[&str]) -> Cycle {
        files.iter().map(|file| file.to_string()).collect()
    }

    #[test]
    fn static_imports_close_a_cycle() {
        let cycles = cycles_of(&[import("a.ts", "b.ts"), import("b.ts", "a.ts")]);

        assert_eq!(cycles, vec![cycle(&["a.ts", "b.ts"])]);
    }

    #[test]
    fn type_only_edge_closes_a_cycle() {
        let type_only = TestEdge {
            kind: EdgeKind::TypeOnly,
            is_type_only: true,
            ..import("b.ts", "a.ts")
        };

        let cycles = cycles_of(&[import("a.ts", "b.ts"), type_only]);

        assert_eq!(cycles, vec![cycle(&["a.ts", "b.ts"])]);
    }

    #[test]
    fn side_effect_edge_closes_a_cycle() {
        let side_effect = TestEdge {
            kind: EdgeKind::SideEffect,
            ..import("b.ts", "a.ts")
        };

        let cycles = cycles_of(&[import("a.ts", "b.ts"), side_effect]);

        assert_eq!(cycles, vec![cycle(&["a.ts", "b.ts"])]);
    }

    #[test]
    fn dynamic_edge_does_not_close_a_cycle() {
        let dynamic = TestEdge {
            kind: EdgeKind::Dynamic,
            ..import("b.ts", "a.ts")
        };

        let cycles = cycles_of(&[import("a.ts", "b.ts"), dynamic]);

        assert!(cycles.is_empty());
    }

    #[test]
    fn dynamic_edge_does_not_hide_a_static_cycle_of_the_same_files() {
        let dynamic = TestEdge {
            kind: EdgeKind::Dynamic,
            ..import("a.ts", "b.ts")
        };

        let cycles = cycles_of(&[import("a.ts", "b.ts"), dynamic, import("b.ts", "a.ts")]);

        assert_eq!(cycles, vec![cycle(&["a.ts", "b.ts"])]);
    }

    #[test]
    fn edge_without_an_import_statement_does_not_close_a_cycle() {
        let structural = TestEdge {
            is_import_statement: false,
            ..import("b.ts", "a.ts")
        };

        let cycles = cycles_of(&[import("a.ts", "b.ts"), structural]);

        assert!(cycles.is_empty());
    }

    #[test]
    fn file_that_imports_itself_is_a_cycle() {
        let cycles = cycles_of(&[import("a.ts", "a.ts")]);

        assert_eq!(cycles, vec![cycle(&["a.ts"])]);
    }

    #[test]
    fn every_script_extension_is_a_script_file() {
        for extension in ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs"] {
            assert!(is_script_file(&format!("a.{extension}")), "{extension}");
        }
    }

    #[test]
    fn other_extensions_are_not_script_files() {
        for path in ["a.py", "a.json", "a.css", "a.d.ts.map", "a"] {
            assert!(!is_script_file(path), "{path}");
        }
    }

    #[test]
    fn edge_through_a_file_that_is_not_a_script_does_not_close_a_cycle() {
        let cycles = cycles_of(&[import("a.ts", "b.json"), import("b.json", "a.ts")]);

        assert!(cycles.is_empty());
    }

    #[test]
    fn scope_drops_a_cycle_with_a_file_outside() {
        let cycles = scoped_cycles_of(
            &["src/**"],
            &[
                import("src/a.ts", "lib/b.ts"),
                import("lib/b.ts", "src/a.ts"),
            ],
        );

        assert!(cycles.is_empty());
    }

    #[test]
    fn scope_keeps_the_cycle_inside_when_another_cycle_joins_it() {
        let cycles = scoped_cycles_of(
            &["src/**"],
            &[
                import("src/a.ts", "src/b.ts"),
                import("src/b.ts", "src/a.ts"),
                import("src/b.ts", "lib/c.ts"),
                import("lib/c.ts", "src/b.ts"),
            ],
        );

        assert_eq!(cycles, vec![cycle(&["src/a.ts", "src/b.ts"])]);
    }

    #[test]
    fn star_in_a_scope_glob_stays_in_one_directory() {
        let edges = [
            import("src/deep/a.ts", "src/deep/b.ts"),
            import("src/deep/b.ts", "src/deep/a.ts"),
        ];

        assert!(scoped_cycles_of(&["src/*.ts"], &edges).is_empty());
        assert_eq!(scoped_cycles_of(&["src/**/*.ts"], &edges).len(), 1);
    }

    #[test]
    fn empty_paths_list_matches_no_file() {
        let edges = [import("a.ts", "b.ts"), import("b.ts", "a.ts")];

        let plugin = TsCyclesPlugin::with_scope(&[]).expect("an empty list is valid");

        assert!(plugin.script_import_cycles(&graph_of(&edges)).is_empty());
        assert!(!plugin.contains("a.ts"));
    }

    #[test]
    fn invalid_glob_is_an_error() {
        let error = TsCyclesPlugin::with_scope(&["src/[a".to_string()]).expect_err("an error");

        assert!(error.contains("src/[a"), "{error}");
    }

    fn config_of(text: &str) -> PluginConfig {
        toml::from_str(text).expect("valid TOML")
    }

    #[test]
    fn config_with_paths_sets_the_scope() {
        let config = config_of("[ts-cycles]\npaths = [\"src/**\"]\n");

        let plugin = TsCyclesPlugin::from_plugin_config(&config)
            .expect("valid config")
            .expect("a scope");

        assert!(plugin.contains("src/a.ts"));
        assert!(!plugin.contains("lib/a.ts"));
    }

    #[test]
    fn config_without_settings_gives_no_scope() {
        for text in ["", "ts-cycles = true\n", "[ts-cycles]\n"] {
            let config = config_of(text);

            assert!(TsCyclesPlugin::from_plugin_config(&config)
                .expect("valid config")
                .is_none());
        }
    }

    #[test]
    fn config_with_an_unknown_key_is_an_error() {
        let config = config_of("[ts-cycles]\npath = [\"src/**\"]\n");

        assert!(TsCyclesPlugin::from_plugin_config(&config).is_err());
    }

    #[test]
    fn config_with_a_misspelled_key_next_to_paths_is_an_error() {
        let config = config_of("[ts-cycles]\npaths = [\"src/**\"]\nignore = [\"a\"]\n");

        assert!(TsCyclesPlugin::from_plugin_config(&config).is_err());
    }

    #[test]
    fn report_marks_a_cycle_inside_the_baseline_as_allowed() {
        let report = CycleReport::compare(
            vec![cycle(&["a.ts", "b.ts"])],
            &[cycle(&["a.ts", "b.ts", "c.ts"])],
        );

        assert!(report.stale.is_empty());
        assert_eq!(report.removable, vec![cycle(&["a.ts", "b.ts", "c.ts"])]);
    }
}
