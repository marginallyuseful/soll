//! `soll diagnose` — auto-detect required provisions and collectors.
//!
//! Runs the full pipeline with all provisions enabled via
//! [`Pipeline::execute_with_attribution`], then inspects which reducers
//! actually resolved specifiers. The result is a recommended
//! `soll.toml` that enables only the provisions, collectors, and plugins
//! the project actually needs.
//!
//! No bespoke detection heuristics — the existing reducers *are* the
//! detection logic. If `FileRelativeReducer` resolves imports, the
//! project needs `file-relative`. If `Rust` reducer resolves specifiers,
//! the project needs the `rust` plugin. Plugin-contributed reducers are
//! mapped back to their owning plugin via [`reducer_to_plugin`].
//! The Python and pytest plugins add graph edges, not specifier wins, so the
//! graph nodes show them: a `.py` file, and a file that a pytest run collects.

use std::collections::{HashMap, HashSet};

use soll_graph::reducer::builtins::barrel_classifier::BARREL;
use soll_graph::reducer::pipeline::PipelineAttribution;
use soll_graph::types::ImportGraph;
use soll_plugin::builtins::pytest::PYTEST_TEST;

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
        }
    }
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
/// Used by [`generate_toml_recommendation`] to emit a `[plugins]` section
/// that covers all built-in plugins, marking detected ones as `true` and
/// undetected ones as `false`.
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

    // [plugins] section — recommend which plugins to enable/disable
    // based on which plugin-contributed reducers resolved specifiers.
    // Only emitted when at least one plugin was detected, to keep the
    // output minimal for projects that don't use any plugin features.
    if !result.detected_plugins.is_empty() {
        lines.push("[plugins]".to_string());
        for &plugin_name in ALL_BUILTIN_PLUGINS {
            let detected = result.detected_plugins.contains(plugin_name);
            if detected {
                // Collect evidence: which reducers from this plugin contributed.
                let evidence: Vec<String> = sorted_wins(&result.reducer_wins)
                    .into_iter()
                    .filter(|(name, count)| {
                        **count > 0 && reducer_to_plugin(name) == Some(plugin_name)
                    })
                    .map(|(name, count)| format!("# {name} resolved {count} specifier(s)"))
                    .collect();
                for comment in &evidence {
                    lines.push(comment.clone());
                }
            }
            lines.push(format!("{plugin_name} = {detected}"));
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
