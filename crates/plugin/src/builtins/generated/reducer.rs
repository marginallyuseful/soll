//! Enrichment reducer that annotates generated dist files with staleness info.
//!
//! After the import graph is fully built (including edges from dist files to
//! their entrypoints added by [`GeneratedEdgeReducer`]), this reducer walks
//! the transitive import graph from each generated dist file, computes the
//! combined input hash (including external dependency composite hashes from
//! the lockfile), and compares it against the embedded hash in the
//! `@soll-generated` header. The result is a [`GeneratedAnnotation`] written
//! to the dist file's graph node.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use serde::{Deserialize, Serialize};
use soll_core::{AnnotationKey, FileId, TypeTag};
use soll_graph::reducer::traits::EnrichmentReducer;
use soll_graph::reducer::types::ReducerContext;

use super::collector::{GeneratedHeaderAnnotation, GENERATED_HEADER};
use super::config::GeneratedConfig;
use super::input_hash::compute_input_hash;

/// Typed annotation key for the freshness result on a dist file's graph node.
///
/// The enrichment reducer writes a [`GeneratedAnnotation`] under this key after
/// computing whether the dist file is stale. Consumers (e.g. the CLI `check`
/// command) read this annotation to report staleness. The
/// [`TypeTag::Generated`] discriminant prevents accidental cross-type
/// deserialization.
pub const GENERATED: AnnotationKey<GeneratedAnnotation> =
    AnnotationKey::new("generated", TypeTag::Generated);

/// Lockfile names to probe in the workspace root when computing external
/// dependency composite hashes.
///
/// The reducer tries each name in order and uses the first one found. If none
/// exists, external dependency hashes are excluded from the input hash (which
/// is consistent as long as the original stamp was also computed without a
/// lockfile).
const LOCKFILE_NAMES: &[&str] = &[
    "pnpm-lock.yaml",
    "package-lock.json",
    "yarn.lock",
    "bun.lock",
];

/// Freshness annotation written to a dist file's graph node.
///
/// Records whether the generated file is stale, what hash was expected
/// (computed from the current transitive import graph), and what hash was
/// found in the file's `@soll-generated` header. Consumers use this to
/// decide whether to re-run the code generator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedAnnotation {
    /// `true` when the embedded hash does not match the computed hash, or
    /// when no hash is embedded at all (unstamped file).
    pub stale: bool,
    /// The hash computed from the current transitive import graph, external
    /// dependency composite hashes, and plugin config.
    pub expected_hash: String,
    /// The hash found in the `@soll-generated` header, or `None` if the
    /// file is unstamped.
    pub actual_hash: Option<String>,
    /// Root-relative paths of the source entrypoints from the header's
    /// `@soll-source` lines.
    pub sources: Vec<String>,
    /// The shell command from the `@soll-command` header line, or `None`
    /// when no command was recorded.  Surfaced in CLI output so users know
    /// exactly how to regenerate a stale file.
    pub command: Option<String>,
}

impl soll_core::annotations::OrderedPayload for GeneratedAnnotation {}

/// Enrichment reducer that computes whether each generated dist file is stale.
///
/// For each graph node matching the configured file patterns, the reducer:
/// 1. Reads the `generated_header` annotation (written by the fact collector,
///    propagated to graph nodes via base_build) to find the embedded hash
///    and source entrypoints.
/// 2. BFS-walks from the dist file via `graph.imports()` — the edges added
///    by the edge reducer make entrypoints (and their transitive deps)
///    reachable from the dist file.
/// 3. Collects content hashes from facts and external dependency composite
///    hashes from the lockfile.
/// 4. Calls [`compute_input_hash`] and compares with the embedded hash.
/// 5. Writes a [`GeneratedAnnotation`] on the dist file's graph node.
#[derive(Debug)]
pub struct GeneratedFileReducer {
    /// Plugin configuration holding the file patterns.
    config: GeneratedConfig,
}

impl GeneratedFileReducer {
    /// Creates a new reducer from the given plugin configuration.
    ///
    /// The config determines which dist files are checked via pattern matching.
    /// The BFS walk starts from each matching dist file and follows edges added
    /// by the edge reducer.
    pub fn new(config: GeneratedConfig) -> Self {
        Self { config }
    }
}

impl EnrichmentReducer for GeneratedFileReducer {
    /// Returns the human-readable name for timing output and diagnostics.
    fn name(&self) -> &str {
        "GeneratedFile"
    }

    /// Walks the import graph from each generated dist file and annotates
    /// it with a [`GeneratedAnnotation`] indicating whether it is stale.
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        if self.config.files.is_empty() {
            return;
        }

        // Find generated file nodes by matching config patterns against graph nodes.
        // Collect the file IDs and their header annotations up front to avoid
        // borrow conflicts when writing annotations later.
        let generated_nodes: Vec<(FileId, Option<GeneratedHeaderAnnotation>)> = ctx
            .graph
            .nodes_by_path()
            .filter(|node| self.config.matches(node.path.as_str()))
            .map(|node| {
                let header: Option<GeneratedHeaderAnnotation> =
                    node.annotations.get(&GENERATED_HEADER);
                (node.file_id, header)
            })
            .collect();

        if generated_nodes.is_empty() {
            return;
        }

        // Build file-to-external-packages index: for each external package,
        // record which source files import it.
        let file_to_externals: HashMap<FileId, Vec<&str>> = {
            let mut map: HashMap<FileId, Vec<&str>> = HashMap::new();
            for (pkg_name, file_ids) in ctx.graph.external_imported_by_iter() {
                for &file_id in file_ids {
                    map.entry(file_id).or_default().push(pkg_name);
                }
            }
            map
        };

        // Load lockfile composite hashes: probe workspace root for lockfiles.
        let composite_hashes = load_lockfile_hashes(ctx.root, ctx.vfs);

        let config_hash = self.config.content_hash();

        // Collect per-dist-file data while borrowing ctx immutably, then
        // write annotations in a separate pass to avoid borrow conflicts.
        let annotations: Vec<(FileId, GeneratedAnnotation)> = generated_nodes
            .iter()
            .map(|(dist_file_id, header_annotation)| {
                // BFS-walk transitive imports from the dist file itself.
                // The edge reducer added edges from dist → entrypoints, so
                // entrypoints and their transitive deps are reachable.
                let mut visited: HashSet<FileId> = HashSet::new();
                let mut queue: VecDeque<FileId> = VecDeque::new();
                visited.insert(*dist_file_id);
                queue.push_back(*dist_file_id);
                while let Some(current) = queue.pop_front() {
                    for edge in ctx.graph.imports(current) {
                        if visited.insert(edge.to) {
                            queue.push_back(edge.to);
                        }
                    }
                }

                // Collect content hashes from facts for all visited files,
                // excluding the dist file itself (it's the output, not an input).
                let source_files: Vec<(&str, [u8; 8])> = visited
                    .iter()
                    .filter(|&&fid| fid != *dist_file_id)
                    .filter_map(|&fid| {
                        let fact = ctx.facts.get(fid)?;
                        Some((fact.path.as_str(), fact.content_hash.0))
                    })
                    .collect();

                // Collect external dep composite hashes for packages imported
                // by any file in the transitive set.
                let mut seen_packages: HashSet<&str> = HashSet::new();
                let external_deps: Vec<(&str, [u8; 32])> = visited
                    .iter()
                    .filter(|&&fid| fid != *dist_file_id)
                    .flat_map(|&fid| {
                        file_to_externals
                            .get(&fid)
                            .map(|v| v.as_slice())
                            .unwrap_or(&[])
                    })
                    .filter(|&&pkg_name| seen_packages.insert(pkg_name))
                    .filter_map(|&pkg_name| composite_hashes.get(pkg_name).map(|h| (pkg_name, h.0)))
                    .collect();

                let expected_hash = compute_input_hash(&source_files, &external_deps, config_hash);

                let actual_hash = header_annotation.as_ref().and_then(|h| h.hash.clone());
                let stale = actual_hash.as_deref() != Some(expected_hash.as_str());

                // Get entrypoints from the header annotation's sources field.
                let sources = header_annotation
                    .as_ref()
                    .map(|h| h.sources.clone())
                    .unwrap_or_default();

                // Propagate the command from the header annotation so it can
                // be surfaced in CLI output for stale files.
                let command = header_annotation.as_ref().and_then(|h| h.command.clone());

                let annotation = GeneratedAnnotation {
                    stale,
                    expected_hash,
                    actual_hash,
                    sources,
                    command,
                };

                (*dist_file_id, annotation)
            })
            .collect();

        // Write annotations to graph nodes.
        for (file_id, annotation) in annotations {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.annotations.set(&GENERATED, &annotation);
            }
        }
    }
}

/// Probes the workspace root for known lockfile names and computes composite
/// hashes for all packages found.
///
/// Returns an empty map if no lockfile is found or if parsing fails. This
/// ensures the reducer degrades gracefully in projects without a lockfile.
fn load_lockfile_hashes(
    root: &Path,
    vfs: &dyn soll_core::Vfs,
) -> HashMap<String, soll_lockfile::PackageCompositeHash> {
    for &name in LOCKFILE_NAMES {
        let lockfile_path = root.join(name);
        if !vfs.is_file(&lockfile_path) {
            continue;
        }
        let content = match vfs.read_to_string(&lockfile_path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let parser = match soll_lockfile::parser::parser_for_path(&lockfile_path) {
            Some(p) => p,
            None => continue,
        };
        let lockfile = match parser.parse(&content) {
            Ok(lf) => lf,
            Err(_) => continue,
        };
        return soll_lockfile::composite::compute_composite_hashes(&lockfile);
    }
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::annotations::Annotations;
    use soll_core::path::RootRelativePath;
    use soll_core::vfs::MemoryFs;
    use soll_core::{DiagnosticBag, Interner, WorkspaceTopology};
    use soll_facts::types::{ContentHash, FactsMap, FileFact};
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::types::{FileNode, ImportGraph};
    use soll_parser::types::ParsedFile;

    use super::super::collector::{GeneratedHeaderAnnotation, GENERATED_HEADER};
    use super::super::config::GeneratedConfig;

    /// Helper: creates a minimal `ParsedFile` for testing.
    fn empty_parsed_file(file_id: FileId) -> ParsedFile {
        ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        }
    }

    /// Helper: adds a file to the graph and facts map with a given content hash.
    fn add_file(
        graph: &mut ImportGraph,
        facts: &mut FactsMap,
        interner: &mut Interner,
        path: &str,
        content_hash_bytes: [u8; 8],
    ) -> FileId {
        let intern_id = interner.intern(path);
        let file_id = FileId::new(intern_id);
        let node = FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        };
        graph.add_node(node);
        let fact = FileFact {
            file_id,
            path: RootRelativePath::new(path),
            category: soll_core::category::FileCategory::Source(
                soll_core::category::Language::TypeScript,
            ),
            content_hash: ContentHash(content_hash_bytes),
            parsed: empty_parsed_file(file_id),
            annotations: Annotations::new(),
        };
        facts.insert(fact);
        file_id
    }

    /// Helper: adds a dist file to the graph with a `generated_header` annotation.
    fn add_dist_file(
        graph: &mut ImportGraph,
        interner: &mut Interner,
        path: &str,
        header: &GeneratedHeaderAnnotation,
    ) -> FileId {
        let intern_id = interner.intern(path);
        let file_id = FileId::new(intern_id);
        let mut annotations = Annotations::new();
        annotations.set(&GENERATED_HEADER, header);
        let node = FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations,
        };
        graph.add_node(node);
        file_id
    }

    /// Helper: adds an import edge from dist → entrypoint (simulating what
    /// the GraphReducer does).
    fn add_dist_to_entrypoint_edge(
        graph: &mut ImportGraph,
        dist_id: FileId,
        entrypoint_id: FileId,
    ) {
        graph.add_edge(soll_graph::types::FileEdge {
            from: dist_id,
            to: entrypoint_id,
            kind: soll_graph::types::EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }

    #[test]
    fn reducer_name() {
        let config = GeneratedConfig { files: vec![] };
        let reducer = GeneratedFileReducer::new(config);
        assert_eq!(reducer.name(), "GeneratedFile");
    }

    #[test]
    fn reducer_annotates_stale_file() {
        let mut graph = ImportGraph::new();
        let mut facts = FactsMap::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add a source file.
        let src_id = add_file(
            &mut graph,
            &mut facts,
            &mut interner,
            "src/index.ts",
            [1u8; 8],
        );

        // Add dist file with a wrong hash.
        let header = GeneratedHeaderAnnotation {
            sources: vec!["src/index.ts".to_string()],
            hash: Some("0000000000000000".to_string()),
            command: None,
        };
        let dist_id = add_dist_file(&mut graph, &mut interner, "dist/index.js", &header);

        // Add edge from dist → entrypoint (simulating GraphReducer).
        add_dist_to_entrypoint_edge(&mut graph, dist_id, src_id);

        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let reducer = GeneratedFileReducer::new(config);

        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        reducer.enrich(&mut ctx);

        let dist_intern_id = ctx.interner.lookup("dist/index.js").unwrap();
        let dist_file_id = FileId::new(dist_intern_id);
        let node = ctx.graph.node(dist_file_id).unwrap();
        let annotation: GeneratedAnnotation = node.annotations.get(&GENERATED).unwrap();

        assert!(annotation.stale);
        assert_eq!(annotation.actual_hash.as_deref(), Some("0000000000000000"));
        assert_ne!(annotation.expected_hash, "0000000000000000");
    }

    #[test]
    fn reducer_annotates_unstamped_file() {
        let mut graph = ImportGraph::new();
        let mut facts = FactsMap::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        let src_id = add_file(
            &mut graph,
            &mut facts,
            &mut interner,
            "src/index.ts",
            [1u8; 8],
        );

        // Dist file with no hash (unstamped).
        let header = GeneratedHeaderAnnotation {
            sources: vec![],
            hash: None,
            command: None,
        };
        let dist_id = add_dist_file(&mut graph, &mut interner, "dist/index.js", &header);

        // Add edge from dist → entrypoint (simulating GraphReducer).
        add_dist_to_entrypoint_edge(&mut graph, dist_id, src_id);

        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let reducer = GeneratedFileReducer::new(config);

        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        reducer.enrich(&mut ctx);

        let dist_intern_id = ctx.interner.lookup("dist/index.js").unwrap();
        let dist_file_id = FileId::new(dist_intern_id);
        let node = ctx.graph.node(dist_file_id).unwrap();
        let annotation: GeneratedAnnotation = node.annotations.get(&GENERATED).unwrap();

        assert!(annotation.stale);
        assert!(annotation.actual_hash.is_none());
    }

    #[test]
    fn reducer_transitive_deps_included_in_hash() {
        let mut graph = ImportGraph::new();
        let mut facts = FactsMap::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add source file and its dependency.
        let src_id = add_file(
            &mut graph,
            &mut facts,
            &mut interner,
            "src/index.ts",
            [1u8; 8],
        );
        let dep_id = add_file(
            &mut graph,
            &mut facts,
            &mut interner,
            "src/utils.ts",
            [2u8; 8],
        );

        // src/index.ts imports src/utils.ts
        graph.add_edge(soll_graph::types::FileEdge {
            from: src_id,
            to: dep_id,
            kind: soll_graph::types::EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });

        // Compute the expected hash including both files.
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let config_hash = config.content_hash();
        let expected = compute_input_hash(
            &[("src/index.ts", [1u8; 8]), ("src/utils.ts", [2u8; 8])],
            &[],
            config_hash,
        );

        // Add dist file with the correct hash.
        let header = GeneratedHeaderAnnotation {
            sources: vec!["src/index.ts".to_string()],
            hash: Some(expected.clone()),
            command: None,
        };
        let dist_id = add_dist_file(&mut graph, &mut interner, "dist/index.js", &header);

        // Add edge from dist → entrypoint (simulating GraphReducer).
        add_dist_to_entrypoint_edge(&mut graph, dist_id, src_id);

        let reducer = GeneratedFileReducer::new(config);

        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        reducer.enrich(&mut ctx);

        let dist_intern_id = ctx.interner.lookup("dist/index.js").unwrap();
        let dist_file_id = FileId::new(dist_intern_id);
        let node = ctx.graph.node(dist_file_id).unwrap();
        let annotation: GeneratedAnnotation = node.annotations.get(&GENERATED).unwrap();

        assert!(!annotation.stale);
        assert_eq!(annotation.expected_hash, expected);
        assert_eq!(annotation.actual_hash.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn reducer_external_dep_no_lockfile() {
        let mut graph = ImportGraph::new();
        let mut facts = FactsMap::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add a source file that imports an external package.
        let src_id = add_file(
            &mut graph,
            &mut facts,
            &mut interner,
            "src/index.ts",
            [1u8; 8],
        );

        // Register external package edge.
        graph.add_external_node(soll_graph::types::ExternalNode {
            name: "lodash".to_string(),
        });
        graph.add_file_to_external_edge(src_id, "lodash");

        // Compute expected hash without external deps (no lockfile available).
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let config_hash = config.content_hash();
        let expected = compute_input_hash(&[("src/index.ts", [1u8; 8])], &[], config_hash);

        // Add dist file with this hash and source entrypoints in the header.
        let header = GeneratedHeaderAnnotation {
            sources: vec!["src/index.ts".to_string()],
            hash: Some(expected.clone()),
            command: None,
        };
        let dist_id = add_dist_file(&mut graph, &mut interner, "dist/index.js", &header);

        // Add edge from dist → entrypoint (simulating GraphReducer).
        add_dist_to_entrypoint_edge(&mut graph, dist_id, src_id);

        let reducer = GeneratedFileReducer::new(config);

        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        reducer.enrich(&mut ctx);

        let dist_intern_id = ctx.interner.lookup("dist/index.js").unwrap();
        let dist_file_id = FileId::new(dist_intern_id);
        let node = ctx.graph.node(dist_file_id).unwrap();
        let annotation: GeneratedAnnotation = node.annotations.get(&GENERATED).unwrap();

        // Hash should match because external deps are excluded on both sides
        // (no lockfile means no composite hashes).
        assert!(!annotation.stale);
        assert_eq!(annotation.expected_hash, expected);
    }
}
