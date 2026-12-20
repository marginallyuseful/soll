//! `soll diagnose` — auto-detect required provisions and collectors.
//!
//! Runs the full pipeline with all provisions enabled via
//! [`Pipeline::execute_with_attribution`], then inspects which reducers
//! actually resolved specifiers. The result is a recommended
//! `soll.toml` that enables only the provisions, collectors, and plugins
//! the project actually needs.
//!
//! Three signals decide the recommendation:
//!
//! - The reducers. If `FileRelativeReducer` resolves imports, the project
//!   needs `file-relative`. If the `Rust` reducer resolves specifiers, the
//!   project needs the `rust` plugin. [`reducer_to_plugin`] maps a
//!   plugin-contributed reducer to its owning plugin.
//! - The graph nodes. The Python and pytest plugins add graph edges, not
//!   specifier wins, so a `.py` file and a file that a pytest run collects
//!   show them.
//! - The measured contribution. [`measure_plugin_contributions`] builds the
//!   graph once for each remaining plugin with that plugin disabled. The plugin
//!   is enabled when the full graph has edges, annotations or external
//!   packages that the build without it lacks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use rayon::prelude::*;
use soll_core::config::SollConfig;
use soll_core::plugin_config::{PluginConfig, PluginEntry};
use soll_core::vfs::Vfs;
use soll_graph::reducer::builtins::barrel_classifier::BARREL;
use soll_graph::reducer::pipeline::PipelineAttribution;
use soll_graph::types::{EdgeKind, ImportGraph};
use soll_plugin::builtins::pytest::PYTEST_TEST;
use soll_plugin::registry::PluginRegistry;

use crate::graph_builder::DiagnoseInputs;

/// Number of per-plugin diagnose builds that run at the same time.
///
/// Each build holds a full graph in memory, so the peak memory grows with this width.
pub const MAX_CONCURRENT_PLUGIN_BUILDS: usize = 3;

const PYTHON_SUFFIX: &str = ".py";
const PYTHON_PLUGIN: &str = "python";
const PYTEST_PLUGIN: &str = "pytest";

/// Summary of diagnose analysis: which reducers contributed and what
/// annotations were found. Used to generate the TOML recommendation.
#[derive(Debug)]
pub struct DiagnoseResult {
    /// Number of specifiers resolved by each reducer (keyed by reducer name).
    pub reducer_wins: HashMap<String, usize>,
    /// Whether any graph node has a barrel annotation.
    pub has_barrel_annotations: bool,
    /// Plugin names detected as active based on reducer attribution.
    ///
    /// Populated by mapping reducer names back to their owning plugin via
    /// [`reducer_to_plugin`]. Only plugins whose reducers actually resolved
    /// specifiers appear here. Plugins that contribute only graph reducers
    /// or fact collectors (without specifier reducers) are not detected by
    /// attribution alone.
    pub detected_plugins: HashSet<String>,
    /// Graph elements each plugin adds beyond its specifier wins, keyed by plugin name.
    ///
    /// Measured by building the graph without the plugin and counting the edges,
    /// node annotations and external packages that only the full build has.
    /// A plugin with a count above zero is recommended as enabled.
    pub plugin_contributions: BTreeMap<String, usize>,
}

impl DiagnoseResult {
    /// Builds a [`DiagnoseResult`] from pipeline attribution and graph state.
    ///
    /// Maps reducer wins to both provisions (core config) and plugins
    /// (plugin config) for a complete `soll.toml` recommendation.
    pub fn from_attribution(attribution: &PipelineAttribution, graph: &ImportGraph) -> Self {
        let reducer_wins = attribution.specifier_wins.clone();
        #[allow(clippy::disallowed_methods)]
        let has_barrel_annotations = graph
            .nodes()
            .any(|node| node.annotations.get(&BARREL).is_some());
        let mut detected_plugins = plugins_detected_from_nodes(graph);
        for (reducer_name, count) in &reducer_wins {
            if *count > 0 {
                if let Some(plugin) = reducer_to_plugin(reducer_name) {
                    detected_plugins.insert(plugin.to_owned());
                }
            }
        }
        Self {
            reducer_wins,
            has_barrel_annotations,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        }
    }

    /// Returns the plugins that own a reducer with a specifier win.
    ///
    /// These plugins are enabled by the win and need no measurement.
    pub fn plugins_with_specifier_wins(&self) -> HashSet<String> {
        self.reducer_wins
            .iter()
            .filter(|(_, count)| **count > 0)
            .filter_map(|(name, _)| reducer_to_plugin(name))
            .map(str::to_owned)
            .collect()
    }

    /// Returns the result with the measured plugin contributions set.
    pub fn with_plugin_contributions(mut self, contributions: BTreeMap<String, usize>) -> Self {
        self.plugin_contributions = contributions;
        self
    }
}

/// Counts the graph elements that `with_plugin` has and `without_plugin` lacks.
///
/// Elements are file edges (by importer path, target path and kind), node
/// annotation keys (by path) and external packages. An annotation that
/// [`soll_core::annotations::Annotation::is_empty`] reports as empty is not counted.
pub fn graph_contribution(with_plugin: &ImportGraph, without_plugin: &ImportGraph) -> usize {
    let edges_without = edge_keys(without_plugin);
    let annotations_without = annotation_keys(without_plugin);
    let new_edges = edge_keys(with_plugin).difference(&edges_without).count();
    let new_annotations = annotation_keys(with_plugin)
        .difference(&annotations_without)
        .count();
    let new_externals = with_plugin
        .external_node_count()
        .saturating_sub(without_plugin.external_node_count());
    new_edges + new_annotations + new_externals
}

fn edge_keys(graph: &ImportGraph) -> HashSet<(String, String, EdgeKind)> {
    graph
        .edge_arena()
        .iter()
        .filter_map(|edge| {
            let from = graph.node(edge.from)?.path.as_str().to_owned();
            let to = graph.node(edge.to)?.path.as_str().to_owned();
            Some((from, to, edge.kind))
        })
        .collect()
}

#[allow(clippy::disallowed_methods)]
fn annotation_keys(graph: &ImportGraph) -> HashSet<(String, String)> {
    graph
        .nodes()
        .flat_map(|node| {
            let path = node.path.as_str();
            node.annotations
                .raw_entries()
                .iter()
                .filter(|annotation| !annotation.is_empty())
                .map(move |annotation| (path.to_owned(), annotation.key.clone()))
        })
        .collect()
}

/// Measures what one built-in plugin adds to the graph of `root`.
///
/// Builds the graph with `plugin_name` disabled from the shared `inputs` and compares
/// it with `full_graph`. Returns the count of graph elements that only the full graph has.
pub fn measure_plugin_contribution(
    root: &Path,
    vfs: &dyn Vfs,
    inputs: &DiagnoseInputs,
    full_graph: &ImportGraph,
    plugin_name: &str,
) -> Result<usize, String> {
    let disabled = PluginConfig {
        plugins: BTreeMap::from([(plugin_name.to_owned(), PluginEntry::Enabled(false))]),
    };
    let registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&disabled)?;
    let (without_plugin, _) = inputs.build(root, vfs, &registry, SollConfig::all_provisions());
    Ok(graph_contribution(full_graph, &without_plugin.graph))
}

/// Measures what each built-in plugin adds to the graph of `root`.
///
/// For every plugin in [`ALL_BUILTIN_PLUGINS`] that is not in `skip`, builds the
/// graph with that plugin disabled and compares it with `full_graph`. The builds
/// share `inputs` and run on the global rayon pool, at most
/// [`MAX_CONCURRENT_PLUGIN_BUILDS`] at a time.
/// Returns the count of graph elements per plugin name.
pub fn measure_plugin_contributions(
    root: &Path,
    vfs: &dyn Vfs,
    inputs: &DiagnoseInputs,
    full_graph: &ImportGraph,
    skip: &HashSet<String>,
) -> Result<BTreeMap<String, usize>, String> {
    let plugins: Vec<&str> = ALL_BUILTIN_PLUGINS
        .iter()
        .copied()
        .filter(|plugin_name| !skip.contains(*plugin_name))
        .collect();
    let counts = par_map_in_chunks(&plugins, MAX_CONCURRENT_PLUGIN_BUILDS, |plugin_name| {
        measure_plugin_contribution(root, vfs, inputs, full_graph, plugin_name)
    });
    plugins
        .into_iter()
        .zip(counts)
        .map(|(plugin_name, count)| Ok((plugin_name.to_owned(), count?)))
        .collect()
}

/// Maps `items` with `map` on the global rayon pool, `width` items at a time.
///
/// Splits `items` into chunks of `width` and finishes each chunk before the next starts.
/// Returns the results in the order of `items`.
pub fn par_map_in_chunks<T, R>(
    items: &[T],
    width: usize,
    map: impl Fn(&T) -> R + Sync + Send,
) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    items
        .chunks(width.max(1))
        .flat_map(|chunk| chunk.par_iter().map(&map).collect::<Vec<R>>())
        .collect()
}

fn plugins_detected_from_nodes(graph: &ImportGraph) -> HashSet<String> {
    let mut detected = HashSet::new();
    #[allow(clippy::disallowed_methods)]
    for node in graph.nodes() {
        if node.path.as_str().ends_with(PYTHON_SUFFIX) {
            detected.insert(PYTHON_PLUGIN.to_owned());
        }
        if node.annotations.has(&PYTEST_TEST) {
            detected.insert(PYTEST_PLUGIN.to_owned());
        }
    }
    detected
}

/// Maps a reducer name to the config provision it belongs to.
///
/// Returns `None` for reducers that are always-on (ExactMatch),
/// plugin-contributed reducers, or unknown reducers.
fn reducer_to_provision(reducer_name: &str) -> Option<&'static str> {
    match reducer_name {
        "FileRelative" | "ExtensionProbe" => Some("file-relative"),
        "TsReplay" => Some("tsconfig-paths"),
        "Workspace" => Some("workspaces"),
        "PackageManager" => Some("package-manager"),
        _ => None,
    }
}

/// Maps a reducer name to the plugin that owns it.
///
/// Returns `None` for core reducers (ExactMatch, FileRelative, etc.)
/// or unknown reducer names. The mapping covers specifier reducers
/// contributed by built-in plugins. Graph reducers (JestConfig,
/// VitestConfig, BunConfig) are not tracked in specifier attribution
/// and therefore not included here.
fn reducer_to_plugin(reducer_name: &str) -> Option<&'static str> {
    match reducer_name {
        "Kotlin" => Some("kotlin"),
        "Php" => Some("php"),
        "Rust" => Some("rust"),
        "Gha" => Some("gha"),
        "VitestAlias" => Some("vitest"),
        _ => None,
    }
}

/// All built-in plugin names, in standard registration order.
///
/// Used by [`generate_toml_recommendation`] and [`measure_plugin_contributions`]
/// to cover all built-in plugins. A plugin is `true` when it resolved a
/// specifier or adds graph elements, and `false` when it adds nothing.
const ALL_BUILTIN_PLUGINS: &[&str] = &[
    "kotlin",
    "php",
    "rust",
    "gha",
    "jest",
    "vitest",
    "bun",
    "dynamic-imports",
    PYTHON_PLUGIN,
    PYTEST_PLUGIN,
];

/// Generates a `soll.toml` recommendation from diagnose results.
///
/// For each provision, emits `true` if a reducer in that provision group
/// resolved at least one specifier, and `false` otherwise. Includes
/// evidence comments showing how many specifiers each reducer resolved.
pub fn generate_toml_recommendation(result: &DiagnoseResult) -> String {
    let mut lines = Vec::new();
    lines.push("# soll.toml — auto-generated by `soll diagnose`".to_string());
    lines.push(String::new());

    // Determine which provisions are needed.
    let mut file_relative_needed = false;
    let mut tsconfig_paths_needed = false;
    let mut workspaces_needed = false;
    let mut package_manager_needed = false;

    // Collect evidence comments per provision.
    let mut evidence: HashMap<&str, Vec<String>> = HashMap::new();

    for (reducer_name, count) in sorted_wins(&result.reducer_wins) {
        if *count == 0 {
            continue;
        }
        if let Some(provision) = reducer_to_provision(reducer_name) {
            match provision {
                "file-relative" => file_relative_needed = true,
                "tsconfig-paths" => tsconfig_paths_needed = true,
                "workspaces" => workspaces_needed = true,
                "package-manager" => package_manager_needed = true,
                _ => {}
            }
            evidence
                .entry(provision)
                .or_default()
                .push(format!("# {reducer_name} resolved {count} specifier(s)"));
        }
    }

    // [resolve] section
    lines.push("[resolve]".to_string());

    emit_provision(
        &mut lines,
        "file-relative",
        file_relative_needed,
        evidence.get("file-relative"),
    );
    emit_provision(
        &mut lines,
        "tsconfig-paths",
        tsconfig_paths_needed,
        evidence.get("tsconfig-paths"),
    );
    emit_provision(
        &mut lines,
        "workspaces",
        workspaces_needed,
        evidence.get("workspaces"),
    );
    emit_provision(
        &mut lines,
        "package-manager",
        package_manager_needed,
        evidence.get("package-manager"),
    );

    lines.push(String::new());

    // [analysis] section
    lines.push("[analysis]".to_string());
    if result.has_barrel_annotations {
        lines.push("# Barrel files detected in the project".to_string());
        lines.push("barrels = true".to_string());
    } else {
        lines.push("barrels = false".to_string());
    }

    lines.push(String::new());

    if !result.detected_plugins.is_empty() || !result.plugin_contributions.is_empty() {
        lines.push("[plugins]".to_string());
        for &plugin_name in ALL_BUILTIN_PLUGINS {
            let wins = sorted_wins(&result.reducer_wins)
                .into_iter()
                .filter(|(name, count)| **count > 0 && reducer_to_plugin(name) == Some(plugin_name))
                .map(|(name, count)| format!("# {name} resolved {count} specifier(s)"));
            lines.extend(wins);
            let contribution = result
                .plugin_contributions
                .get(plugin_name)
                .copied()
                .unwrap_or(0);
            if contribution > 0 {
                lines.push(format!(
                    "# {plugin_name} adds {contribution} edge(s), annotation(s) or package(s)"
                ));
            }
            let enabled = result.detected_plugins.contains(plugin_name) || contribution > 0;
            lines.push(format!("{plugin_name} = {enabled}"));
        }
        lines.push(String::new());
    }

    lines.join("\n")
}

fn sorted_wins(wins: &HashMap<String, usize>) -> Vec<(&String, &usize)> {
    let mut sorted: Vec<(&String, &usize)> = wins.iter().collect();
    sorted.sort_unstable_by(|a, b| a.0.cmp(b.0));
    sorted
}

/// Emits a single provision line with optional evidence comments.
fn emit_provision(
    lines: &mut Vec<String>,
    name: &str,
    enabled: bool,
    evidence: Option<&Vec<String>>,
) {
    if let Some(comments) = evidence {
        for comment in comments {
            lines.push(comment.clone());
        }
    }
    lines.push(format!("{name} = {enabled}"));
}
