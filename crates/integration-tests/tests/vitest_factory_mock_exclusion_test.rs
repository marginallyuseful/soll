use std::path::{Path, PathBuf};

use soll_core::config::SollConfig;
use soll_core::{FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::vitest_mock::VITEST_MOCK_SITES;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::builtins::vitest_factory_mock::{
    ExcludedEdge, EXCLUDED_EDGES, VITEST_FACTORY_MOCK_REASON,
};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::{EdgeKind, ImportGraph};
use soll_plugin::registry::PluginRegistry;

const MODULE: &str = "export const value = 1;\nexport type Value = number;\n";

const CONFIG: &str = r#"export default {
  test: {
    include: ["src/**/*.test.ts", "checks/**/*.ts"],
    setupFiles: ["./setup/global.test.ts"],
  },
};
"#;

struct Project {
    graph: ImportGraph,
    interner: Interner,
}

impl Project {
    fn build(files: &[(&str, &str)], config: SollConfig) -> Self {
        let root = Path::new("/project");
        let mut fs = MemoryFs::new();
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut file_set: rustc_hash::FxHashSet<String> = rustc_hash::FxHashSet::default();
        for (path, content) in files {
            fs.add_file(&format!("/project/{path}"), content);
            paths.push(PathBuf::from(format!("/project/{path}")));
            file_set.insert(path.to_string());
        }
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let plugin_registry = PluginRegistry::new().with_defaults();
        let input = PipelineInput {
            files: &paths,
            root,
            topology: &topology,
            vfs: &fs,
            file_set: Some(&file_set),
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(config)
            .with_registry(plugin_registry.build_fact_registry())
            .with_plugin_reducers(plugin_registry.build_reducers())
            .build(&input, &mut ReducerCache::new());
        Self {
            graph: result.graph,
            interner: result.interner,
        }
    }

    fn with_test(test_path: &str, test_source: &str, extra: &[(&str, &str)]) -> Self {
        let mut files = vec![(test_path, test_source), ("src/x.ts", MODULE)];
        files.extend_from_slice(extra);
        Self::build(&files, SollConfig::default())
    }

    fn id(&self, path: &str) -> FileId {
        FileId::new(
            self.interner
                .lookup(path)
                .unwrap_or_else(|| panic!("'{path}' is a known path")),
        )
    }

    fn edges(&self, from: &str, to: &str) -> Vec<(EdgeKind, bool)> {
        let to = self.id(to);
        self.graph
            .imports(self.id(from))
            .filter(|edge| edge.to == to)
            .map(|edge| (edge.kind, edge.is_type_only))
            .collect()
    }

    fn selects(&self, changed: &str, file: &str) -> bool {
        AffectedSet::compute(&[self.id(changed)], &self.graph).is_affected(self.id(file))
    }

    fn excluded(&self, file: &str) -> Vec<ExcludedEdge> {
        self.graph
            .node(self.id(file))
            .and_then(|node| node.annotations.get(&EXCLUDED_EDGES))
            .unwrap_or_default()
    }
}

fn test_source(body: &str) -> String {
    format!("import {{ it, vi }} from \"vitest\";\n{body}\n")
}

macro_rules! vitest_factory_mock_exclusion_removes {
    ($($name:ident: $path:expr, $body:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let project = Project::with_test(
                    $path,
                    &test_source($body),
                    &[("vitest.config.ts", CONFIG), ("setup/global.test.ts", "export {};\n")],
                );
                assert_eq!(project.edges($path, "src/x.ts"), [], "body: {}", $body);
                assert!(!project.selects("src/x.ts", $path));
                assert_eq!(
                    project.excluded($path),
                    [ExcludedEdge {
                        to: "src/x.ts".to_string(),
                        specifier: "./x".to_string(),
                        reason: VITEST_FACTORY_MOCK_REASON.to_string(),
                    }]
                );
            }
        )*
    };
}

vitest_factory_mock_exclusion_removes! {
    vitest_factory_mock_exclusion_removes_static_import_and_mock_edge:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({ value: 2 }));"#,
    vitest_factory_mock_exclusion_removes_literal_dynamic_import:
        "src/a.test.ts",
        r#"vi.mock("./x", () => ({ value: 2 })); it("a", async () => { await import("./x"); });"#,
    vitest_factory_mock_exclusion_removes_in_spec_file:
        "src/a.spec.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({ value: 2 }));"#,
    vitest_factory_mock_exclusion_removes_do_mock_before_import:
        "src/a.test.ts",
        r#"it("a", async () => { vi.doMock("./x", () => ({ value: 2 })); await import("./x"); });"#,
    vitest_factory_mock_exclusion_removes_do_mock_without_import:
        "src/a.test.ts",
        r#"it("a", () => { vi.doMock("./x", () => ({ value: 2 })); });"#,
}

macro_rules! vitest_factory_mock_exclusion_keeps {
    ($($name:ident: $path:expr, $body:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let project = Project::with_test(
                    $path,
                    &test_source($body),
                    &[("vitest.config.ts", CONFIG), ("setup/global.test.ts", "export {};\n")],
                );
                assert!(
                    project
                        .edges($path, "src/x.ts")
                        .iter()
                        .any(|(kind, is_type_only)| *kind != EdgeKind::TypeOnly && !is_type_only),
                    "body: {}",
                    $body
                );
                assert!(project.selects("src/x.ts", $path));
                assert_eq!(project.excluded($path), []);
            }
        )*
    };
}

vitest_factory_mock_exclusion_keeps! {
    vitest_factory_mock_exclusion_keeps_mock_without_import:
        "src/a.test.ts",
        r#"vi.mock("./x", () => ({ value: 2 }));"#,
    vitest_factory_mock_exclusion_keeps_mock_with_type_only_import:
        "src/a.test.ts",
        r#"import type { Value } from "./x"; vi.mock("./x", () => ({ value: 2 }));"#,
    vitest_factory_mock_exclusion_keeps_automock:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x");"#,
    vitest_factory_mock_exclusion_keeps_import_original_parameter:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", async (original) => ({ ...(await original()) }));"#,
    vitest_factory_mock_exclusion_keeps_import_actual_in_factory:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", async () => ({ ...(await vi.importActual("./x")) }));"#,
    vitest_factory_mock_exclusion_keeps_import_actual_with_other_spelling:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({})); it("a", async () => { await vi.importActual("../src/x"); });"#,
    vitest_factory_mock_exclusion_keeps_import_mock:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({})); it("a", async () => { await vi.importMock("./x"); });"#,
    vitest_factory_mock_exclusion_keeps_unmock:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({})); vi.unmock("./x");"#,
    vitest_factory_mock_exclusion_keeps_do_unmock:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({})); it("a", () => { vi.doUnmock("./x"); });"#,
    vitest_factory_mock_exclusion_keeps_unresolved_import_actual:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({})); it("a", async () => { await vi.importActual("./missing"); });"#,
    vitest_factory_mock_exclusion_keeps_import_expression_path:
        "src/a.test.ts",
        r#"import { value } from "./x"; vi.mock(import("./x"), () => ({ value: 2 }));"#,
    vitest_factory_mock_exclusion_keeps_mock_in_test_callback:
        "src/a.test.ts",
        r#"import { value } from "./x"; it("a", () => { vi.mock("./x", () => ({})); });"#,
    vitest_factory_mock_exclusion_keeps_reexport_of_the_module:
        "src/a.test.ts",
        r#"import { value } from "./x"; export * from "./x"; vi.mock("./x", () => ({}));"#,
    vitest_factory_mock_exclusion_keeps_do_mock_after_static_import:
        "src/a.test.ts",
        r#"import { value } from "./x"; it("a", () => { vi.doMock("./x", () => ({})); });"#,
    vitest_factory_mock_exclusion_keeps_do_mock_after_dynamic_import:
        "src/a.test.ts",
        r#"it("a", async () => { await import("./x"); vi.doMock("./x", () => ({})); });"#,
    vitest_factory_mock_exclusion_keeps_do_mock_after_import_with_other_spelling:
        "src/a.test.ts",
        r#"it("a", async () => { await import("../src/x"); vi.doMock("./x", () => ({})); });"#,
    vitest_factory_mock_exclusion_keeps_do_mock_with_import_original_parameter:
        "src/a.test.ts",
        r#"it("a", async () => { vi.doMock("./x", (original) => original()); await import("./x"); });"#,
    vitest_factory_mock_exclusion_keeps_file_that_is_not_a_test:
        "src/helpers.ts",
        r#"import { value } from "./x"; vi.mock("./x", () => ({ value: 2 }));"#,
}

#[test]
fn vitest_factory_mock_exclusion_keeps_type_only_edge() {
    let path = "src/a.test.ts";
    let project = Project::with_test(
        path,
        &test_source(
            r#"import type { Value } from "./x"; import { value } from "./x"; vi.mock("./x", () => ({}));"#,
        ),
        &[],
    );

    let edges = project.edges(path, "src/x.ts");

    assert!(!edges.is_empty(), "the type-only edge stays");
    assert!(
        edges
            .iter()
            .all(|(kind, is_type_only)| *kind == EdgeKind::TypeOnly || *is_type_only),
        "edges: {edges:?}"
    );
    assert_eq!(project.excluded(path).len(), 1);
}

#[test]
fn vitest_factory_mock_exclusion_do_mock_ignores_type_only_static_import() {
    let path = "src/a.test.ts";
    let project = Project::with_test(
        path,
        &test_source(
            r#"import type { Value } from "./x"; it("a", () => { vi.doMock("./x", () => ({})); });"#,
        ),
        &[],
    );

    assert_eq!(
        project.edges(path, "src/x.ts"),
        [(EdgeKind::Resolved, true)]
    );
    assert_eq!(project.excluded(path).len(), 1);
}

#[test]
fn vitest_factory_mock_exclusion_applies_to_file_in_config_include() {
    let path = "checks/a.ts";
    let project = Project::build(
        &[
            (
                path,
                &test_source(
                    r#"import { value } from "../src/x"; vi.mock("../src/x", () => ({}));"#,
                ),
            ),
            ("src/x.ts", MODULE),
            ("vitest.config.ts", CONFIG),
            ("setup/global.test.ts", "export {};\n"),
        ],
        SollConfig::default(),
    );

    assert_eq!(project.edges(path, "src/x.ts"), []);
    assert_eq!(project.edges(path, "vitest.config.ts").len(), 1);
}

#[test]
fn vitest_factory_mock_exclusion_keeps_setup_file_and_its_modules() {
    let setup = test_source(
        r#"import { value } from "../src/x"; import "./shared.test"; vi.mock("../src/x", () => ({}));"#,
    );
    let shared =
        test_source(r#"import { value } from "../src/y"; vi.mock("../src/y", () => ({}));"#);
    let project = Project::build(
        &[
            ("setup/global.test.ts", &setup),
            ("setup/shared.test.ts", &shared),
            ("src/x.ts", MODULE),
            ("src/y.ts", MODULE),
            ("src/a.test.ts", "export {};\n"),
            ("vitest.config.ts", CONFIG),
        ],
        SollConfig::default(),
    );

    assert!(!project.edges("setup/global.test.ts", "src/x.ts").is_empty());
    assert!(!project.edges("setup/shared.test.ts", "src/y.ts").is_empty());
    assert!(project.selects("src/x.ts", "src/a.test.ts"));
    assert!(project.selects("src/y.ts", "src/a.test.ts"));
}

#[test]
fn vitest_factory_mock_exclusion_keeps_path_through_another_module() {
    let path = "src/a.test.ts";
    let project = Project::with_test(
        path,
        &test_source(
            r#"import { value } from "./x"; import { user } from "./user"; vi.mock("./x", () => ({}));"#,
        ),
        &[(
            "src/user.ts",
            "import { value } from \"./x\";\nexport const user = value;\n",
        )],
    );

    assert_eq!(project.edges(path, "src/x.ts"), []);
    assert_eq!(project.edges("src/user.ts", "src/x.ts").len(), 1);
    assert!(project.selects("src/x.ts", path));
}

#[test]
fn vitest_factory_mock_exclusion_adds_manual_mock_edge_for_automock() {
    let path = "src/a.test.ts";
    let body = test_source(
        r#"import { value } from "./x"; import { other } from "./other"; vi.mock("./x"); vi.mock("./other");"#,
    );
    let project = Project::with_test(
        path,
        &body,
        &[
            ("src/other.ts", MODULE),
            ("src/__mocks__/x.ts", MODULE),
            ("src/__mocks__/other.js", MODULE),
            ("src/__mocks__/unused.ts", MODULE),
        ],
    );

    assert_eq!(project.edges(path, "src/__mocks__/x.ts").len(), 1);
    assert_eq!(project.edges(path, "src/__mocks__/other.js").len(), 1);
    assert_eq!(project.edges(path, "src/__mocks__/unused.ts"), []);
    assert!(project.selects("src/__mocks__/x.ts", path));
    assert!(project.selects("src/x.ts", path));
}

#[test]
fn vitest_factory_mock_exclusion_adds_no_manual_mock_edge_for_factory() {
    let path = "src/a.test.ts";
    let project = Project::with_test(
        path,
        &test_source(r#"import { value } from "./x"; vi.mock("./x", () => ({}));"#),
        &[("src/__mocks__/x.ts", MODULE)],
    );

    assert_eq!(project.edges(path, "src/__mocks__/x.ts"), []);
}

#[test]
fn vitest_factory_mock_exclusion_option_off_keeps_the_graph() {
    let path = "src/a.test.ts";
    let body = test_source(
        r#"import { value } from "./x"; import { other } from "./other"; vi.mock("./x", () => ({})); vi.mock("./other");"#,
    );
    let files = [
        (path, body.as_str()),
        ("src/x.ts", MODULE),
        ("src/other.ts", MODULE),
        ("src/__mocks__/other.ts", MODULE),
    ];
    let mut off = SollConfig::default();
    off.analysis.vitest_factory_mock_exclusion = false;

    let disabled = Project::build(&files, off);
    let enabled = Project::build(&files, SollConfig::default());

    assert_eq!(
        disabled.edges(path, "src/x.ts"),
        [(EdgeKind::Resolved, false), (EdgeKind::Dynamic, false)]
    );
    assert_eq!(disabled.edges(path, "src/__mocks__/other.ts"), []);
    assert_eq!(disabled.excluded(path), []);
    assert_eq!(disabled.graph.edge_count(), enabled.graph.edge_count() + 1);
    for project in [&disabled, &enabled] {
        assert!(project
            .graph
            .nodes()
            .all(|node| !node.annotations.has(&VITEST_MOCK_SITES)));
    }
}
