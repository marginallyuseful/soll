//! Property-based equivalence tests between old GraphBuilder and new FactsPipelineBuilder.
//!
//! Generates random sets of TypeScript files with random import statements and
//! verifies both pipelines produce graphs with the same node count.

use std::path::PathBuf;

use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::build::GraphBuilder;
use filescope_graph::facts_pipeline::FactsPipelineBuilder;
use filescope_resolver::typescript::TypeScriptResolver;
use proptest::prelude::*;

/// Generates a valid TypeScript identifier.
fn ts_ident() -> impl Strategy<Value = String> {
    prop::string::string_regex("[a-z][a-z0-9]{0,15}").unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Both pipelines must produce the same node count for random file sets.
    #[test]
    fn equivalence_proptest_node_count_matches(
        names in prop::collection::vec(ts_ident(), 1..6)
    ) {
        let unique: Vec<_> = {
            let mut seen = std::collections::HashSet::new();
            names.into_iter().filter(|n| seen.insert(n.clone())).collect()
        };

        let mut fs = MemoryFs::new();
        let mut files = Vec::new();

        for (i, name) in unique.iter().enumerate() {
            let path = format!("/p/src/{name}.ts");
            // Each file exports its name. Files after the first import from the previous file.
            let content = if i == 0 {
                format!("export const {name} = 1;\n")
            } else {
                let prev = &unique[i - 1];
                format!("import {{ {prev} }} from './{prev}';\nexport const {name} = {prev};\n")
            };
            fs.add_file(&path, &content);
            files.push(PathBuf::from(&path));
        }

        let topology_old = WorkspaceTopology::empty();
        let resolver = TypeScriptResolver::new(topology_old);
        let old = GraphBuilder::new().build(&files, &resolver, &fs);

        let topology_new = WorkspaceTopology::empty();
        let new = FactsPipelineBuilder::new().build(
            &files,
            std::path::Path::new("/p"),
            &topology_new,
            &fs,
        );

        prop_assert_eq!(
            old.graph.node_count(),
            new.graph.node_count(),
            "node count mismatch for {} files",
            unique.len()
        );
    }

    /// Both pipelines must agree on test file classification.
    #[test]
    fn equivalence_proptest_test_classification_matches(
        name in ts_ident()
    ) {
        let mut fs = MemoryFs::new();
        let test_path = format!("/p/src/{name}.test.ts");
        let src_path = format!("/p/src/{name}.ts");
        fs.add_file(&src_path, &format!("export const {name} = 1;"));
        fs.add_file(&test_path, &format!("import {{ {name} }} from './{name}';\ntest('{name}', () => {{}});"));

        let files: Vec<PathBuf> = vec![src_path.into(), test_path.into()];

        let topology_old = WorkspaceTopology::empty();
        let resolver = TypeScriptResolver::new(topology_old);
        let old = GraphBuilder::new().build(&files, &resolver, &fs);

        let topology_new = WorkspaceTopology::empty();
        let new = FactsPipelineBuilder::new().build(
            &files,
            std::path::Path::new("/p"),
            &topology_new,
            &fs,
        );

        let old_tests = old.graph.nodes().filter(|n| n.is_test_file).count();
        let new_tests = new.graph.nodes().filter(|n| n.is_test_file).count();

        prop_assert_eq!(old_tests, new_tests, "test classification mismatch");
    }
}
