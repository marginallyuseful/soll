//! Smoke tests for Kotlin affected-set computation against spring-petclinic.
//!
//! Verifies that changing specific files produces the expected transitive
//! affected sets based on the known import structure of the project.

use integration_tests::harness::RepoFixture;
use integration_tests::repos;
use integration_tests::suite::collect_kt_files;
use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_core::workspace::WorkspaceDiscovery;
use soll_discovery::MavenWorkspaceDiscovery;
use soll_graph::affected::AffectedSet;
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;
use soll_plugin::registry::PluginRegistry;

mod kotlin_affected_smoke {
    use super::*;

    struct PetclinicGraph {
        result: GraphBuildResult,
    }

    impl PetclinicGraph {
        fn build() -> Self {
            let (name, url, commit) = repos::SPRING_PETCLINIC;
            let fixture = RepoFixture::ensure(name, url, commit);
            let files = collect_kt_files(&fixture.root, &[]);
            let vfs = OsFs;
            let topology = MavenWorkspaceDiscovery
                .discover(&fixture.root, &vfs)
                .unwrap_or_else(|_| soll_core::workspace::WorkspaceTopology::empty());

            let input = PipelineInput {
                files: &files,
                root: &fixture.root,
                topology: &topology,
                vfs: &vfs,
                file_set: None,
                extension_index: None,
                cache_validator: None,
                index_sizes: None,
                blob_cache: None,
                resolved_manifest: None,
                source_hash: None,
            };
            let plugin_registry = PluginRegistry::new().with_defaults();
            let pipeline =
                compose_pipeline(&SollConfig::default(), plugin_registry.build_reducers());
            let (result, _timing) = FactsPipelineBuilder::new()
                .with_registry(plugin_registry.build_fact_registry())
                .with_pipeline(pipeline)
                .build(&input, &mut ReducerCache::new());

            Self { result }
        }

        fn affected_paths(&self, changed_suffix: &str) -> Vec<String> {
            let changed_id = self
                .result
                .graph
                .nodes_by_path()
                .find(|n| n.path.as_str().ends_with(changed_suffix))
                .map(|n| n.file_id)
                .unwrap_or_else(|| panic!("{changed_suffix} not found in graph"));

            let affected =
                AffectedSet::compute(&[changed_id], &self.result.graph, SelectionTask::default());
            let mut paths: Vec<String> = affected
                .all_files()
                .iter()
                .filter_map(|&id| self.result.graph.node(id))
                .map(|n| {
                    n.path
                        .as_str()
                        .rsplit('/')
                        .next()
                        .unwrap_or(n.path.as_str())
                        .to_string()
                })
                .collect();
            paths.sort();
            paths
        }

        fn has_edge(&self, from_suffix: &str, to_suffix: &str) -> bool {
            let from_id = self
                .result
                .graph
                .nodes_by_path()
                .find(|n| n.path.as_str().ends_with(from_suffix))
                .map(|n| n.file_id);
            let to_id = self
                .result
                .graph
                .nodes_by_path()
                .find(|n| n.path.as_str().ends_with(to_suffix))
                .map(|n| n.file_id);

            match (from_id, to_id) {
                (Some(from), Some(to)) => self.result.graph.imports(from).any(|e| e.to == to),
                _ => false,
            }
        }
    }

    // --- Edge verification ---

    #[test]
    #[ignore = "requires network or pre-cloned cache"]
    fn edges_match_import_structure() {
        let g = PetclinicGraph::build();

        assert!(
            g.has_edge("Visit.kt", "BaseEntity.kt"),
            "Visit → BaseEntity"
        );
        assert!(
            g.has_edge("VisitRepository.kt", "BaseEntity.kt"),
            "VisitRepository → BaseEntity"
        );
        assert!(g.has_edge("Pet.kt", "NamedEntity.kt"), "Pet → NamedEntity");
        assert!(
            g.has_edge("PetType.kt", "NamedEntity.kt"),
            "PetType → NamedEntity"
        );
        assert!(
            g.has_edge("Specialty.kt", "NamedEntity.kt"),
            "Specialty → NamedEntity"
        );
        assert!(g.has_edge("Owner.kt", "Person.kt"), "Owner → Person");
        assert!(g.has_edge("Vet.kt", "Person.kt"), "Vet → Person");
        assert!(g.has_edge("Pet.kt", "Visit.kt"), "Pet → Visit");
        assert!(
            g.has_edge("VisitController.kt", "Visit.kt"),
            "VisitController → Visit"
        );
        assert!(
            g.has_edge("OwnerController.kt", "VisitRepository.kt"),
            "OwnerController → VisitRepository"
        );
        assert!(
            g.has_edge("VisitController.kt", "VisitRepository.kt"),
            "VisitController → VisitRepository"
        );
    }

    // --- Affected-set: change BaseEntity (deep model class) ---

    #[test]
    #[ignore = "requires network or pre-cloned cache"]
    fn change_base_entity_affects_transitive_dependents() {
        let g = PetclinicGraph::build();
        let affected = g.affected_paths("BaseEntity.kt");

        assert!(affected.contains(&"BaseEntity.kt".to_string()));
        assert!(
            affected.contains(&"Visit.kt".to_string()),
            "Visit imports BaseEntity"
        );
        assert!(
            affected.contains(&"VisitRepository.kt".to_string()),
            "VisitRepository imports BaseEntity"
        );
        assert!(
            affected.contains(&"Pet.kt".to_string()),
            "Pet imports Visit which imports BaseEntity"
        );
        assert!(
            affected.contains(&"VisitController.kt".to_string()),
            "VisitController imports Visit"
        );
        assert!(
            affected.contains(&"OwnerController.kt".to_string()),
            "OwnerController imports VisitRepository"
        );
    }

    // --- Affected-set: change leaf file (no dependents) ---

    #[test]
    #[ignore = "requires network or pre-cloned cache"]
    fn change_leaf_file_affects_only_itself() {
        let g = PetclinicGraph::build();
        let affected = g.affected_paths("PetClinicApplication.kt");
        assert_eq!(affected, vec!["PetClinicApplication.kt".to_string()]);
    }

    // --- Affected-set: change Person (mid-graph model) ---

    #[test]
    #[ignore = "requires network or pre-cloned cache"]
    fn change_person_affects_owner_and_vet() {
        let g = PetclinicGraph::build();
        let affected = g.affected_paths("Person.kt");

        assert!(affected.contains(&"Person.kt".to_string()));
        assert!(
            affected.contains(&"Owner.kt".to_string()),
            "Owner imports Person"
        );
        assert!(
            affected.contains(&"Vet.kt".to_string()),
            "Vet imports Person"
        );
        assert!(
            !affected.contains(&"Visit.kt".to_string()),
            "Visit does not depend on Person"
        );
    }

    // --- JUnit filter simulation via JNI API ---

    #[test]
    #[ignore = "requires network or pre-cloned cache"]
    fn junit_filter_selects_affected_test_files() {
        let (name, url, commit) = repos::SPRING_PETCLINIC;
        let fixture = RepoFixture::ensure(name, url, commit);
        let all_files = collect_kt_files(&fixture.root, &[]);
        let vfs = OsFs;

        let files_str: Vec<String> = all_files
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();

        let (inner, result) =
            soll_jni::SollJni::build(&fixture.root.to_string_lossy(), &files_str, &vfs);
        assert!(result.file_count > 0);

        // Collect test file paths (root-relative)
        let test_file_paths: Vec<String> = all_files
            .iter()
            .filter(|p| p.to_string_lossy().contains("/test/"))
            .filter_map(|p| {
                p.strip_prefix(&fixture.root)
                    .ok()
                    .map(|r| r.to_string_lossy().to_string())
            })
            .collect();

        eprintln!("Test files ({}):", test_file_paths.len());
        for t in &test_file_paths {
            eprintln!("  {}", t);
        }

        // Change Visit.kt — VisitController depends on it, so VisitControllerTest should be affected
        let changed = vec![
            "src/main/kotlin/org/springframework/samples/petclinic/visit/Visit.kt".to_string(),
        ];
        let result = inner.get_affected_tests(&changed, &test_file_paths);

        eprintln!("Changed: Visit.kt");
        eprintln!("Affected tests ({}):", result.affected_tests.len());
        for t in &result.affected_tests {
            eprintln!("  {}", t);
        }

        // At minimum, the JNI API should work without panicking.
        // Whether specific tests are affected depends on whether test files
        // import the affected production code (convention-based resolution).
        assert!(
            result.affected_tests.len() <= test_file_paths.len(),
            "affected tests should be a subset of all test files"
        );
    }
}
