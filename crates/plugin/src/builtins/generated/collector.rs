//! `GeneratedGraphReducer` — reads `@soll-generated` headers from dist files
//! and adds import edges from dist files to their configured entrypoints.
//!
//! This graph reducer runs after specifier resolution has completed. For each
//! configured dist file it:
//! 1. Reads the first 4 KB of the file via VFS to extract the `@soll-generated`
//!    header (bypassing the parse pipeline's file-size threshold).
//! 2. Writes a [`GeneratedHeaderAnnotation`] to the dist file's graph node.
//! 3. Adds import edges from the dist file to each configured entrypoint,
//!    allowing the normal affected-set BFS to propagate source changes through
//!    entrypoints to dist files automatically.

use std::path::Path;

use serde::{Deserialize, Serialize};
use soll_core::FileId;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge};

use super::comment_syntax::CommentSyntax;
use super::config::GeneratedConfig;
use super::header::parse_header;

/// Annotation key used to store the parsed generated-file header.
///
/// Consumers (e.g. the enrichment reducer) look up this key on a graph node's
/// annotations to retrieve the `GeneratedHeaderAnnotation` for a dist file.
pub const GENERATED_HEADER_KEY: &str = "generated_header";

/// Serialized form of the `@soll-generated` header stored as a graph node annotation.
///
/// Written by [`GeneratedGraphReducer`] during graph reduction and read by the
/// enrichment reducer when computing whether a dist file is stale. Two states
/// are possible:
///
/// - **Stamped**: `sources` is non-empty and `hash` is `Some`. The dist file
///   contains a complete header left by a previous `soll config generated --write`.
/// - **Unstamped**: `sources` is empty and `hash` is `None`. The dist file is
///   listed in the plugin config but has never been stamped (or the header was
///   manually removed). The reducer will treat this as stale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedHeaderAnnotation {
    /// Repository-relative source paths extracted from `@soll-source` lines,
    /// in the order they appear in the header.
    pub sources: Vec<String>,

    /// The hex string from the `@soll-hash` line, or `None` when the line is
    /// absent (either the file is unstamped or the hash line was omitted).
    pub hash: Option<String>,
}

/// Maximum number of bytes read from a dist file for header extraction.
///
/// Only the first 4 KB is needed because headers are always at the top of the
/// file. This keeps I/O minimal even for very large bundled dist files.
const HEADER_READ_LIMIT: usize = 4096;

/// Reads `@soll-generated` headers and adds entrypoint edges for configured dist files.
///
/// Registered as a [`GraphReducer`] by `GeneratedPlugin`. Runs after specifier
/// resolution is complete but before enrichment reducers.
///
/// For each configured dist file present in the graph, this reducer:
/// 1. Reads the first 4 KB via VFS to extract the `@soll-generated` header.
/// 2. Writes a [`GeneratedHeaderAnnotation`] to the dist file's graph node.
/// 3. Adds import edges from the dist file to each configured entrypoint,
///    so the enrichment reducer and affected-set BFS can reach source files
///    by walking imports from the dist file.
#[derive(Debug)]
pub struct GeneratedGraphReducer {
    /// Plugin configuration holding the dist-to-entrypoints mappings.
    config: GeneratedConfig,
}

impl GeneratedGraphReducer {
    /// Creates a new `GeneratedGraphReducer` from the given plugin configuration.
    ///
    /// If `config.sources` is empty the reducer's `reduce()` method returns
    /// immediately without touching the graph.
    pub fn new(config: GeneratedConfig) -> Self {
        Self { config }
    }
}

impl GraphReducer for GeneratedGraphReducer {
    /// Returns the human-readable reducer name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "GeneratedFile"
    }

    /// Reads headers from configured dist files and adds entrypoint edges.
    ///
    /// For each source in the config:
    /// 1. Look up the dist file node by interned path. Skip silently if not in graph.
    /// 2. Read the first 4 KB of the dist file via VFS.
    /// 3. Parse the `@soll-generated` header and write the annotation.
    /// 4. Add import edges from dist file → each configured entrypoint.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        if self.config.sources.is_empty() {
            return;
        }

        // Collect all annotation writes and edges to add, then apply them.
        // This avoids borrow conflicts with ctx.
        let mut annotations: Vec<(FileId, GeneratedHeaderAnnotation)> = Vec::new();
        let mut edges: Vec<FileEdge> = Vec::new();

        for source in &self.config.sources {
            // Look up the dist file in the graph.
            let Some(dist_intern_id) = ctx.interner.lookup(&source.dist) else {
                continue;
            };
            let dist_file_id = FileId::new(dist_intern_id);

            // Skip if the dist file is not in the graph (not discovered).
            if ctx.graph.node(dist_file_id).is_none() {
                continue;
            }

            // Read the first 4 KB of the dist file via VFS.
            let dist_path = ctx.root.join(&source.dist);
            let content = match ctx.vfs.read_to_string(&dist_path) {
                Ok(c) => c,
                Err(_) => {
                    // File unreadable — treat as unstamped.
                    annotations.push((
                        dist_file_id,
                        GeneratedHeaderAnnotation {
                            sources: Vec::new(),
                            hash: None,
                        },
                    ));
                    continue;
                }
            };

            // Truncate to the header budget to avoid scanning large files.
            let header_region = if content.len() > HEADER_READ_LIMIT {
                &content[..HEADER_READ_LIMIT]
            } else {
                content.as_str()
            };

            // Detect comment syntax from the file extension.
            let annotation = match CommentSyntax::for_path(Path::new(&source.dist)) {
                Some(syntax) => match parse_header(header_region, &syntax) {
                    Some(parsed) => GeneratedHeaderAnnotation {
                        sources: parsed.sources,
                        hash: parsed.hash,
                    },
                    None => GeneratedHeaderAnnotation {
                        sources: Vec::new(),
                        hash: None,
                    },
                },
                // Unknown extension — treat as unstamped.
                None => GeneratedHeaderAnnotation {
                    sources: Vec::new(),
                    hash: None,
                },
            };

            annotations.push((dist_file_id, annotation));

            // Add import edges from dist file → each configured entrypoint.
            for ep in &source.entrypoints {
                if let Some(ep_intern_id) = ctx.interner.lookup(ep.as_str()) {
                    let ep_file_id = FileId::new(ep_intern_id);
                    // Only add edge if the entrypoint is in the graph.
                    if ctx.graph.node(ep_file_id).is_some() {
                        edges.push(FileEdge {
                            from: dist_file_id,
                            to: ep_file_id,
                            kind: EdgeKind::Resolved,
                            is_type_only: false,
                            symbol_flow: None,
                        });
                    }
                }
            }
        }

        // Apply annotations to graph nodes.
        for (file_id, annotation) in annotations {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.annotations.set(GENERATED_HEADER_KEY, &annotation);
            }
        }

        // Apply edges.
        for edge in edges {
            ctx.graph.add_edge(edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use soll_core::annotations::Annotations;
    use soll_core::path::RootRelativePath;
    use soll_core::vfs::MemoryFs;
    use soll_core::{DiagnosticBag, FileId, Interner, WorkspaceTopology};
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::traits::GraphReducer;
    use soll_graph::types::{FileNode, ImportGraph};

    use super::super::config::{GeneratedConfig, GeneratedSource};

    /// Helper: adds a file node to the graph and interner.
    fn add_node(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
        let intern_id = interner.intern(path);
        let file_id = FileId::new(intern_id);
        let node = FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        };
        graph.add_node(node);
        file_id
    }

    #[test]
    fn reducer_name() {
        let config = GeneratedConfig { sources: vec![] };
        let reducer = GeneratedGraphReducer::new(config);
        assert_eq!(reducer.name(), "GeneratedFile");
    }

    #[test]
    fn reducer_extracts_header_and_adds_edges() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add dist file and source entrypoint to the graph.
        let dist_id = add_node(&mut graph, &mut interner, "dist/index.js");
        let src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        // Write a stamped dist file to the VFS.
        vfs.add(
            Path::new("/tmp/test-project/dist/index.js"),
            "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;",
        );

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/index.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let reducer = GeneratedGraphReducer::new(config);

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

        reducer.reduce(&mut ctx);

        // Verify the header annotation was written.
        let node = ctx.graph.node(dist_id).unwrap();
        let header: GeneratedHeaderAnnotation = node.annotations.get(GENERATED_HEADER_KEY).unwrap();
        assert_eq!(header.sources, vec!["src/index.ts"]);
        assert_eq!(header.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));

        // Verify the edge from dist → src was added.
        let edges: Vec<_> = ctx.graph.imports(dist_id).collect();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].to, src_id);
        assert_eq!(edges[0].kind, EdgeKind::Resolved);
    }

    #[test]
    fn reducer_skips_undiscovered_dist_file() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add source entrypoint but NOT the dist file.
        let _src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/index.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let reducer = GeneratedGraphReducer::new(config);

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

        // Should not panic — just skip silently.
        reducer.reduce(&mut ctx);
    }

    #[test]
    fn reducer_handles_file_without_header() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        let dist_id = add_node(&mut graph, &mut interner, "dist/index.js");
        let src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        // Write a dist file WITHOUT a header.
        vfs.add(
            Path::new("/tmp/test-project/dist/index.js"),
            "const x = 1;\n",
        );

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/index.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let reducer = GeneratedGraphReducer::new(config);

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

        reducer.reduce(&mut ctx);

        // Verify unstamped annotation.
        let node = ctx.graph.node(dist_id).unwrap();
        let header: GeneratedHeaderAnnotation = node.annotations.get(GENERATED_HEADER_KEY).unwrap();
        assert!(header.sources.is_empty());
        assert!(header.hash.is_none());

        // Verify the edge from dist → src was still added.
        let edges: Vec<_> = ctx.graph.imports(dist_id).collect();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].to, src_id);
    }

    #[test]
    fn reducer_handles_large_file_header_extraction() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        let dist_id = add_node(&mut graph, &mut interner, "dist/bundle.js");
        let _src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        // Create a file >100KB with a valid header at the top.
        let header = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash deadbeef12345678\n// @end-soll-generated\n";
        let padding = "x".repeat(200_000); // >100KB
        let content = format!("{header}{padding}");

        vfs.add(Path::new("/tmp/test-project/dist/bundle.js"), &content);

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/bundle.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let reducer = GeneratedGraphReducer::new(config);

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

        reducer.reduce(&mut ctx);

        // Even though the file is >100KB, the header should be extracted.
        let node = ctx.graph.node(dist_id).unwrap();
        let ann: GeneratedHeaderAnnotation = node.annotations.get(GENERATED_HEADER_KEY).unwrap();
        assert_eq!(ann.sources, vec!["src/index.ts"]);
        assert_eq!(ann.hash.as_deref(), Some("deadbeef12345678"));
    }
}
