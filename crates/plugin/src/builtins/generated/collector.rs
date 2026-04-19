//! `GeneratedFileCollector` — reads `@soll-generated` headers from dist files.
//!
//! This collector is responsible for extracting the `@soll-generated` header
//! embedded in bundled dist files at fact-extraction time. It emits a
//! `generated_header` annotation on every configured dist file, recording the
//! source paths and input hash stored in the header (or marking the file as
//! unstamped when no header is present).
//!
//! The enrichment reducer (Task 6) later reads these annotations to recompute
//! the expected hash and compare it against the stored one.

use std::path::Path;

use serde::{Deserialize, Serialize};
use soll_core::category::Language;
use soll_core::{DiagnosticBag, Interner};
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

use super::comment_syntax::CommentSyntax;
use super::config::GeneratedConfig;
use super::header::parse_header;

/// Annotation key used to store the parsed generated-file header.
///
/// Consumers (e.g. the enrichment reducer) look up this key on a `FileFact`'s
/// annotations to retrieve the `GeneratedHeaderAnnotation` for a dist file.
pub const GENERATED_HEADER_KEY: &str = "generated_header";

/// Serialized form of the `@soll-generated` header stored as a fact annotation.
///
/// Written by [`GeneratedFileCollector`] during fact extraction and read by the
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

/// Extracts `@soll-generated` headers from configured dist files.
///
/// Registered with the fact-collector pipeline by `GeneratedFreshnessPlugin`.
/// The collector only processes files listed in `config.sources` via the
/// `data_file_filter` mechanism; all other files are skipped automatically.
///
/// For each matching dist file the collector:
/// 1. Detects the appropriate comment syntax from the file extension.
/// 2. Attempts to parse the `@soll-generated` header block.
/// 3. Emits a [`GeneratedHeaderAnnotation`] under [`GENERATED_HEADER_KEY`].
///
/// An unstamped (but configured) file still receives an annotation with empty
/// `sources` and `hash: None` so the reducer can identify it as needing
/// a stamp rather than treating it as unconfigured.
#[derive(Debug)]
pub struct GeneratedFileCollector {
    /// Plugin configuration holding the dist-to-entrypoints mappings.
    config: GeneratedConfig,

    /// Pre-built file filter derived from the dist paths in `config`.
    ///
    /// Stored as an `Option` so that an empty config returns `None` from
    /// `data_file_filter()`, preventing the pipeline from processing any
    /// data files for projects that have not configured the plugin.
    filter: Option<FileFilter>,
}

impl GeneratedFileCollector {
    /// Creates a new `GeneratedFileCollector` from the given plugin configuration.
    ///
    /// If `config.sources` is empty the returned collector has no active filter
    /// and will never be invoked for any file.
    pub fn new(config: GeneratedConfig) -> Self {
        let filter = if config.sources.is_empty() {
            None
        } else {
            let patterns = config
                .sources
                .iter()
                .map(|s| s.dist.clone())
                .collect::<Vec<_>>();
            Some(FileFilter::Glob(patterns))
        };
        Self { config, filter }
    }
}

impl FactCollector for GeneratedFileCollector {
    /// Returns the human-readable collector name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "GeneratedFile"
    }

    /// Returns an empty language slice because this collector uses `data_file_filter`
    /// rather than language-based dispatch.
    fn languages(&self) -> &[Language] {
        &[]
    }

    /// Declares that no AST is required — this collector works entirely from raw
    /// source text to extract the embedded header comment.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    /// Returns the glob-based filter that restricts processing to configured dist
    /// files, or `None` when no dist files are configured (making the collector
    /// a no-op for that project).
    fn data_file_filter(&self) -> Option<&FileFilter> {
        self.filter.as_ref()
    }

    /// Extracts the `@soll-generated` header from a configured dist file.
    ///
    /// Steps:
    /// 1. Verify the file is a known dist path via `config.source_for_dist()`.
    ///    Returns the default (empty) output for unconfigured files.
    /// 2. Detect the comment syntax from the file's extension.
    /// 3. Parse the header. If found, emit sources and hash; if not, emit an
    ///    empty annotation marking the file as unstamped.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Only process files explicitly listed in the plugin config.
        if self.config.source_for_dist(ctx.path.as_str()).is_none() {
            return CollectorOutput::default();
        }

        let annotation = match CommentSyntax::for_path(Path::new(ctx.path.as_str())) {
            Some(syntax) => match parse_header(ctx.source, &syntax) {
                Some(parsed) => GeneratedHeaderAnnotation {
                    sources: parsed.sources,
                    hash: parsed.hash,
                },
                None => GeneratedHeaderAnnotation {
                    sources: Vec::new(),
                    hash: None,
                },
            },
            // Unknown extension — treat as unstamped rather than skipping.
            None => GeneratedHeaderAnnotation {
                sources: Vec::new(),
                hash: None,
            },
        };

        let mut output = CollectorOutput::default();
        output.annotations.set(GENERATED_HEADER_KEY, &annotation);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
    use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext};

    fn make_context<'a>(
        source: &'a str,
        path: &'a RootRelativePath,
        file_id: FileId,
    ) -> CollectorContext<'a> {
        CollectorContext {
            ast: AstContext::Json {
                value: &serde_json::Value::Null,
            },
            source,
            path,
            file_id,
            imports: &[],
        }
    }

    #[test]
    fn collector_name() {
        let config = GeneratedConfig { sources: vec![] };
        let collector = GeneratedFileCollector::new(config);
        assert_eq!(collector.name(), "GeneratedFile");
    }

    #[test]
    fn collector_ast_requirement_is_none() {
        let config = GeneratedConfig { sources: vec![] };
        let collector = GeneratedFileCollector::new(config);
        assert_eq!(collector.ast_requirement(), AstRequirement::None);
    }

    #[test]
    fn collector_extracts_header_from_configured_file() {
        use super::super::config::GeneratedSource;

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/index.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let collector = GeneratedFileCollector::new(config);

        let source = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;";
        let path = RootRelativePath::new("dist/index.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/index.js"));
        let ctx = make_context(source, &path, file_id);
        let mut diagnostics = DiagnosticBag::new();

        let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
        let header: GeneratedHeaderAnnotation =
            output.annotations.get(GENERATED_HEADER_KEY).unwrap();
        assert_eq!(header.sources, vec!["src/index.ts"]);
        assert_eq!(header.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
    }

    #[test]
    fn collector_skips_unconfigured_file() {
        let config = GeneratedConfig { sources: vec![] };
        let collector = GeneratedFileCollector::new(config);

        let source = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\n";
        let path = RootRelativePath::new("dist/index.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/index.js"));
        let ctx = make_context(source, &path, file_id);
        let mut diagnostics = DiagnosticBag::new();

        let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(!output.annotations.has(GENERATED_HEADER_KEY));
    }

    #[test]
    fn collector_handles_file_without_header() {
        use super::super::config::GeneratedSource;

        let config = GeneratedConfig {
            sources: vec![GeneratedSource {
                dist: "dist/index.js".to_string(),
                entrypoints: vec!["src/index.ts".to_string()],
            }],
        };
        let collector = GeneratedFileCollector::new(config);

        let source = "const x = 1;\n";
        let path = RootRelativePath::new("dist/index.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/index.js"));
        let ctx = make_context(source, &path, file_id);
        let mut diagnostics = DiagnosticBag::new();

        let output = collector.collect(&ctx, &mut interner, &mut diagnostics);
        let header: GeneratedHeaderAnnotation =
            output.annotations.get(GENERATED_HEADER_KEY).unwrap();
        assert!(header.hash.is_none());
        assert!(header.sources.is_empty());
    }
}
