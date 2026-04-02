//! Single-file fact extraction.
//!
//! [`extract_file_fact`] is the leaf operation of the extraction pipeline:
//! given a path and supporting context, it classifies the file, reads it,
//! hashes its contents, parses it for imports/exports, runs registered fact
//! collectors, and assembles the result into a [`FileFact`].
//!
//! Keeping this function as a pure transformation (no mutation of shared
//! state, no I/O side effects beyond the `Vfs` read) makes the extraction
//! step safe to parallelize across files.

use std::path::Path;

use filescope_core::{
    category::Language, Diagnostic, DiagnosticBag, ErrorCode, FileCategory, FileId, Interner,
    RootRelativePath, Vfs,
};
use filescope_parser::types::ParsedFile;
use oxc_parser::Parser;
use oxc_span::SourceType;

use crate::custom::registry::FactCollectorRegistry;
use crate::custom::traits::CollectorContext;
use crate::types::{ContentHash, FileFact};

/// Maximum file size in bytes before tree-sitter parsing is skipped.
///
/// Files above this threshold are treated as leaf nodes with no imports or
/// exports. This avoids spending hundreds of milliseconds parsing bundled
/// output files (e.g. `dist/index.js`) that will never have meaningful
/// import edges. The content hash is still computed so change detection
/// works correctly.
///
/// 50 KiB is chosen because the largest hand-written source files in typical
/// TypeScript monorepos are well below this, while bundled outputs are
/// consistently above it.
const MAX_PARSE_SIZE: usize = 50 * 1024;

/// Extracts a [`FileFact`] from a single file.
///
/// Returns `None` when the file should not be analyzed — either because it is
/// not a TypeScript-family source file, the path is outside the project root,
/// or the VFS cannot read it (in the last case an [`ErrorCode::IoError`]
/// diagnostic is also pushed).
///
/// # Arguments
///
/// - `path` — absolute path to the file on the virtual filesystem.
/// - `root` — absolute path to the project root; used to compute the
///   root-relative path stored in the returned [`FileFact`].
/// - `file_id` — pre-interned identifier for this file.
/// - `interner` — shared string interner; passed through to the parser so
///   module specifiers are interned into the same table.
/// - `vfs` — virtual filesystem used to read file content; injected so tests
///   can use [`filescope_core::MemoryFs`] without touching the real disk.
/// - `diagnostics` — sink for non-fatal errors encountered during extraction.
/// - `registry` — fact collectors to run after the core parse. Each collector
///   walks the oxc AST and contributes additional facts (test cases, dynamic
///   imports). Pass an empty registry to skip all collectors.
pub fn extract_file_fact(
    path: &Path,
    root: &Path,
    file_id: FileId,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
) -> Option<FileFact> {
    // Step 1: classify the file. Only TypeScript-family Source files are parsed;
    // anything else (Data, Config, Unknown) is skipped silently.
    let category = FileCategory::from_path(path);
    let language = match category {
        FileCategory::Source(lang) if lang.is_typescript_family() => lang,
        // Non-source or non-TS files have no import graph; skip without a
        // diagnostic because callers may legitimately pass any path from a
        // directory walk.
        _ => return None,
    };

    // Step 2: compute the root-relative path before performing I/O so we can
    // bail cheaply if the path escapes the project root.
    let rel_path = RootRelativePath::from_absolute(path, root)?;

    // Step 3: read the file content. An I/O failure is a real error (the file
    // was expected to exist) so we record a diagnostic and return None.
    let content = match vfs.read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::IoError,
                    format!("cannot read {}: {}", path.display(), err),
                )
                .with_file(path.to_string_lossy().into_owned()),
            );
            return None;
        }
    };

    // Step 4: hash the content for incremental cache invalidation.
    let content_hash = ContentHash::from_bytes(content.as_bytes());

    // Step 5: skip tree-sitter parsing for oversized files. Bundled output
    // files (e.g. dist/index.js) can be megabytes and take hundreds of ms
    // to parse, yet they never have meaningful import edges. Treat them as
    // leaf nodes with an empty ParsedFile so they still appear in the graph
    // for change detection via content_hash.
    if content.len() > MAX_PARSE_SIZE {
        let rel_str = rel_path.as_str();
        diagnostics.push(
            Diagnostic::new(
                ErrorCode::ParseSkipped,
                format!(
                    "skipped parsing {} ({} bytes exceeds {} byte threshold)",
                    rel_str,
                    content.len(),
                    MAX_PARSE_SIZE,
                ),
            )
            .with_file(rel_str.to_owned()),
        );
        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed: ParsedFile {
                file_id,
                imports: Vec::new(),
                exports: Vec::new(),
                dynamic_imports: Vec::new(),
                test_cases: Vec::new(),
            },
        });
    }

    // Step 6: determine whether to use the TSX grammar (supports JSX).
    let is_tsx = matches!(
        language,
        Language::TypeScriptReact | Language::JavaScriptReact
    );

    // Step 6: parse the file for imports, exports, and dynamic imports.
    // Record the diagnostic count before parsing so that any diagnostics the
    // parser pushes can be annotated with the root-relative file path. The
    // parser operates on a raw source string and has no knowledge of the file
    // system location, so the caller is responsible for this annotation.
    let diag_count_before = diagnostics.len();
    let mut parsed =
        filescope_parser::parse_typescript(&content, file_id, is_tsx, interner, diagnostics);
    // Attach the root-relative file path to every diagnostic the parser added.
    let rel_path_str = rel_path.as_str().to_owned();
    for diag in &mut diagnostics.diagnostics_mut()[diag_count_before..] {
        if diag.file.is_none() {
            diag.file = Some(rel_path_str.clone());
        }
    }

    // Step 7: run fact collectors if the registry is non-empty.
    // Re-parse with oxc to get the Program AST for collectors. parse_typescript
    // allocates its own arena and drops it before returning, so collectors need
    // their own Allocator + parse pass. The double-parse is intentional and cheap
    // (~15-50 µs per file for oxc).
    if !registry.is_empty() {
        let allocator = oxc_allocator::Allocator::default();
        let source_type = if is_tsx {
            SourceType::tsx()
        } else {
            SourceType::ts()
        };
        let parser_ret = Parser::new(&allocator, &content, source_type).parse();

        let ctx = CollectorContext {
            program: &parser_ret.program,
            source: &content,
            path: &rel_path,
            file_id,
            is_tsx,
            imports: &parsed.imports,
        };

        for collector in registry.collectors() {
            let output = collector.collect(&ctx, interner, diagnostics);
            parsed.dynamic_imports.extend(output.dynamic_imports);
            parsed.test_cases.extend(output.test_cases);
        }
    }

    Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash,
        parsed,
    })
}
