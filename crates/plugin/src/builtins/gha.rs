//! Built-in plugin for GitHub Actions workflow files.
//!
//! Registers the GHA specifier reducer for resolving workflow/action
//! references. No configurable features — the reducer is always active
//! when the plugin is enabled.
//!
//! Provides two projections:
//! - `soll affected gha` — returns the list of affected CI jobs.
//! - `soll inspect gha` — returns all CI jobs with their dependencies.

use std::collections::HashSet;

use serde::Serialize;
use soll_core::gha::GHA_JOB;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::gha::GhaReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

/// A single job entry in the GHA affected projection output.
#[derive(Debug, Serialize)]
struct GhaAffectedJob {
    /// Workflow file path relative to repo root.
    workflow: String,
    /// Job key from the workflow YAML.
    job: String,
}

/// Output of `soll affected gha`.
#[derive(Debug, Serialize)]
struct GhaAffectedData {
    /// List of affected CI jobs.
    jobs: Vec<GhaAffectedJob>,
}

/// A single job entry in the GHA inspect projection output.
#[derive(Debug, Serialize)]
struct GhaInspectJob {
    /// Workflow file path relative to repo root.
    workflow: String,
    /// Job key from the workflow YAML.
    job: String,
    /// Direct `needs:` dependencies.
    needs: Vec<String>,
    /// Local action file paths referenced by step `uses:`.
    actions: Vec<String>,
}

/// Output of `soll inspect gha`.
#[derive(Debug, Serialize)]
struct GhaInspectData {
    /// All GHA jobs in the graph.
    jobs: Vec<GhaInspectJob>,
}

/// Built-in plugin for GitHub Actions workflow files.
///
/// Provides specifier resolution for GHA `uses:` references and
/// projections for affected/inspect commands. The reducer runs at
/// `ReducerPhase::Early` so it executes before `ExactMatchReducer`.
#[derive(Debug)]
pub struct GhaPlugin;

impl Plugin for GhaPlugin {
    fn name(&self) -> &str {
        "gha"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(GhaReducer))]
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
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        let Some(affected) = ctx.affected else {
            return Ok(None);
        };
        let mut jobs = Vec::new();

        for &file_id in affected.all_files() {
            if let Some(node) = ctx.graph.node(file_id) {
                if let Some(info) = node.annotations.get(&GHA_JOB) {
                    jobs.push(GhaAffectedJob {
                        workflow: info.workflow.clone(),
                        job: info.job_key,
                    });
                }
            }
        }

        jobs.sort_by(|a, b| (&a.workflow, &a.job).cmp(&(&b.workflow, &b.job)));
        Ok(Some(Box::new(GhaAffectedData { jobs })))
    }

    fn inspect_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        let mut jobs = Vec::new();

        #[allow(clippy::disallowed_methods)]
        for node in ctx.graph.nodes() {
            if let Some(info) = node.annotations.get(&GHA_JOB) {
                // Collect action imports (non-virtual-node paths).
                let actions: Vec<String> = ctx
                    .graph
                    .imports(node.file_id)
                    .filter_map(|edge| {
                        let target_path = edge.to.resolve(ctx.interner);
                        if !target_path.contains('#') {
                            Some(target_path.to_owned())
                        } else {
                            None
                        }
                    })
                    .collect();

                jobs.push(GhaInspectJob {
                    workflow: info.workflow.clone(),
                    job: info.job_key.clone(),
                    needs: info.needs,
                    actions,
                });
            }
        }

        jobs.sort_by(|a, b| (&a.workflow, &a.job).cmp(&(&b.workflow, &b.job)));
        Some(Box::new(GhaInspectData { jobs }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use soll_core::gha::{GhaJobInfo, GHA_JOB};
    use soll_core::{Annotations, FileId, Interner, RootRelativePath};
    use soll_facts::types::FactsMap;
    use soll_graph::affected::AffectedSet;
    use soll_graph::types::{FileNode, ImportGraph};
    use soll_graph::SelectionTask;

    use crate::traits::{Plugin, ProjectionContext};

    /// Helper to create a virtual job node in the graph with GHA annotations.
    fn make_job_node(
        graph: &mut ImportGraph,
        interner: &mut Interner,
        workflow: &str,
        job: &str,
        needs: Vec<String>,
    ) -> FileId {
        let path = format!("{workflow}#{job}");
        let id = FileId::new(interner.intern(&path));
        let mut annotations = Annotations::new();
        annotations.set(
            &GHA_JOB,
            &GhaJobInfo {
                job_key: job.to_owned(),
                workflow: workflow.to_owned(),
                needs,
            },
        );
        graph.add_node(FileNode {
            file_id: id,
            path: RootRelativePath::new(&path),
            annotations,
        });
        id
    }

    #[test]
    fn name_returns_gha() {
        let plugin = GhaPlugin;
        assert_eq!(plugin.name(), "gha");
    }

    #[test]
    fn no_features() {
        let plugin = GhaPlugin;
        assert!(plugin.features().is_empty());
    }

    #[test]
    fn correct_component_counts() {
        let plugin = GhaPlugin;
        let enabled = HashSet::new();

        assert_eq!(plugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 1);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(plugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn gha_affected_projection_returns_affected_jobs() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        let build_id = make_job_node(
            &mut graph,
            &mut interner,
            ".github/workflows/ci.yml",
            "build",
            vec![],
        );
        let _test_id = make_job_node(
            &mut graph,
            &mut interner,
            ".github/workflows/ci.yml",
            "test",
            vec!["build".to_string()],
        );

        // Only "build" is affected.
        let affected = AffectedSet::compute(&[build_id], &graph, SelectionTask::default());
        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: Some(&affected),
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GhaPlugin;
        let projection = plugin.affected_projection(&ctx).unwrap();
        assert!(projection.is_some());

        let json = serde_json::to_value(&*projection.unwrap()).unwrap();
        let jobs = json["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0]["job"], "build");
        assert_eq!(jobs[0]["workflow"], ".github/workflows/ci.yml");
    }

    #[test]
    fn gha_affected_projection_returns_none_without_affected_set() {
        let interner = Interner::new();
        let graph = ImportGraph::new();
        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: None,
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GhaPlugin;
        assert!(plugin.affected_projection(&ctx).unwrap().is_none());
    }

    #[test]
    fn gha_inspect_projection_returns_all_jobs() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        make_job_node(
            &mut graph,
            &mut interner,
            ".github/workflows/ci.yml",
            "build",
            vec![],
        );
        make_job_node(
            &mut graph,
            &mut interner,
            ".github/workflows/ci.yml",
            "test",
            vec!["build".to_string()],
        );

        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: None,
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GhaPlugin;
        let projection = plugin.inspect_projection(&ctx);
        assert!(projection.is_some());

        let json = serde_json::to_value(&*projection.unwrap()).unwrap();
        let jobs = json["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 2);
    }
}
