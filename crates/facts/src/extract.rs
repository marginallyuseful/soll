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

use oxc_ast::ast::Statement;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::annotations::Annotations;
use soll_core::{
    category::{DataLanguage, Language},
    Diagnostic, DiagnosticBag, ErrorCode, FileCategory, FileId, Interner, ModuleSpecifier,
    RootRelativePath, Span, Vfs,
};
use soll_parser::types::{ExportKind, ImportRecord};

use std::collections::{HashMap, HashSet};

use crate::css::{css_imports, is_css_path};
use crate::custom::non_literal::report_non_literal_specifiers;
use crate::custom::registry::FactCollectorRegistry;
use crate::custom::rust_cfg::RUST_CFG;
use crate::custom::rust_macro_use::RUST_KIND;
use crate::custom::rust_test::RUST_OVERSIZED;
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};
use crate::incomplete_parse::{report_incomplete_parse, IncompleteParse, INCOMPLETE_PARSE};
use crate::python::{
    doctest_imports, fact_annotations, has_doctest_prompt, has_python_references, is_doctest_text,
    PYTHON_OVERSIZED,
};
use crate::types::{ContentHash, FileFact};

fn extract_css_file(
    path: &Path,
    rel_path: RootRelativePath,
    category: FileCategory,
    file_id: FileId,
    interner: &mut Interner,
    vfs: &dyn Vfs,
) -> Option<FileFact> {
    let content = vfs.read_to_string(path).ok()?;
    let imports = css_imports(&content, interner);
    if imports.is_empty() {
        return None;
    }
    Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash: ContentHash::from_bytes(content.as_bytes()),
        parsed: soll_parser::types::ParsedFile {
            file_id,
            imports,
            exports: Vec::new(),
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    })
}

/// Gives a text file with doctest examples a Python fact, so the Python reducer adds its edges.
/// The examples get the path refs, sites and reports of the code of a Python file.
/// An oversized file gets the oversized Python fact; a file with no import, path ref or site gets none.
fn extract_doctest_text(
    path: &Path,
    rel_path: RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
) -> Option<FileFact> {
    let limit = source_parse_limit(Language::Python, &rel_path, registry) as u64;
    let size = vfs.file_size(path).ok()?;
    let Ok(content) = vfs.read_to_string(path) else {
        return non_utf8_doctest_text(path, rel_path, file_id, size, vfs, diagnostics, registry);
    };
    if size > limit {
        return oversized_doctest_text(&content, size, rel_path, file_id, diagnostics, registry);
    }
    let imports = doctest_imports(&content, &rel_path, file_id, interner);
    let annotations = fact_annotations(&Annotations::new(), &content, rel_path.as_str());
    if imports.is_empty() && !has_python_references(&annotations) {
        return None;
    }
    report_non_literal_specifiers(&annotations, rel_path.as_str(), diagnostics);
    Some(FileFact {
        file_id,
        path: rel_path,
        category: FileCategory::Source(Language::Python),
        content_hash: ContentHash::from_bytes(content.as_bytes()),
        parsed: soll_parser::types::ParsedFile {
            file_id,
            imports,
            exports: Vec::new(),
            annotations: Annotations::new(),
        },
        annotations,
    })
}

/// Gives a text file with a doctest prompt that is not valid UTF-8 the opaque Python fact.
/// Soll cannot read its examples, so the taint step selects it, and the report names it.
fn non_utf8_doctest_text(
    path: &Path,
    rel_path: RootRelativePath,
    file_id: FileId,
    size: u64,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
) -> Option<FileFact> {
    let bytes = vfs.read(path).ok()?;
    if !has_doctest_prompt(&String::from_utf8_lossy(&bytes)) {
        return None;
    }
    if size > source_parse_limit(Language::Python, &rel_path, registry) as u64 {
        report_oversized_file(Language::Python, &rel_path, size, registry, diagnostics);
    } else {
        report_non_utf8_file(&rel_path, diagnostics);
    }
    Some(opaque_python_fact(
        ContentHash::from_bytes(&bytes),
        rel_path,
        file_id,
    ))
}

/// Gives a Python file that the VFS cannot read as UTF-8 the opaque Python fact.
/// The fact has the hash of the raw bytes. A file that the VFS cannot read at all gets no fact.
fn opaque_python_fact_of_bytes(
    path: &Path,
    rel_path: &RootRelativePath,
    file_id: FileId,
    vfs: &dyn Vfs,
) -> Option<FileFact> {
    let bytes = vfs.read(path).ok()?;
    Some(opaque_python_fact(
        ContentHash::from_bytes(&bytes),
        rel_path.clone(),
        file_id,
    ))
}

fn read_failure(rel_path: &RootRelativePath, error: &std::io::Error) -> Diagnostic {
    Diagnostic::new(
        ErrorCode::IoError,
        format!("cannot read {}: {}", rel_path.as_str(), error),
    )
    .with_file(rel_path.as_str().to_owned())
}

/// Reports a Python file or doctest text file that soll cannot read as UTF-8.
pub(crate) fn report_non_utf8_file(rel_path: &RootRelativePath, diagnostics: &mut DiagnosticBag) {
    diagnostics.push(
        Diagnostic::new(
            ErrorCode::IoError,
            format!(
                "cannot read {}: the file is not valid UTF-8, so soll selects every test that can reach it",
                rel_path.as_str()
            ),
        )
        .with_file(rel_path.as_str().to_owned()),
    );
}

/// Returns `true` for the opaque fact of a Python file within its parse limit.
/// Such a fact comes from a file that is not valid UTF-8, because no other file gets it.
pub(crate) fn is_non_utf8_python_fact(
    fact: &FileFact,
    size: u64,
    registry: &FactCollectorRegistry,
) -> bool {
    matches!(fact.category, FileCategory::Source(Language::Python))
        && fact.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
        && size <= source_parse_limit(Language::Python, &fact.path, registry) as u64
}

fn opaque_python_fact(
    content_hash: ContentHash,
    rel_path: RootRelativePath,
    file_id: FileId,
) -> FileFact {
    let mut annotations = Annotations::new();
    annotations.set(&PYTHON_OVERSIZED, &true);
    FileFact {
        file_id,
        path: rel_path,
        category: FileCategory::Source(Language::Python),
        content_hash,
        parsed: soll_parser::types::ParsedFile {
            file_id,
            imports: Vec::new(),
            exports: Vec::new(),
            annotations: Annotations::new(),
        },
        annotations,
    }
}

/// Gives an oversized text file with a doctest prompt the fact of an oversized Python file.
/// The graph treats the file as opaque, and the report names it.
fn oversized_doctest_text(
    content: &str,
    size: u64,
    rel_path: RootRelativePath,
    file_id: FileId,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
) -> Option<FileFact> {
    if !has_doctest_prompt(content) {
        return None;
    }
    report_oversized_file(Language::Python, &rel_path, size, registry, diagnostics);
    Some(opaque_python_fact(
        ContentHash::from_bytes(content.as_bytes()),
        rel_path,
        file_id,
    ))
}

#[derive(Clone, Copy)]
enum CollectorPass<'a> {
    Source,
    Forced(&'a str),
    DataFile,
    Oversized,
}

impl CollectorPass<'_> {
    fn selects(self, collector: &dyn FactCollector, path: &RootRelativePath) -> bool {
        match self {
            CollectorPass::Source => collector.file_filter().is_none_or(|f| f.matches(path)),
            CollectorPass::Forced(name) => {
                collector.name() == name || collector.file_filter().is_none_or(|f| f.matches(path))
            }
            CollectorPass::DataFile => collector
                .data_file_filter()
                .is_some_and(|f| f.matches(path)),
            CollectorPass::Oversized => collector
                .oversized_file_filter()
                .is_some_and(|f| f.matches(path)),
        }
    }

    fn needs_deep_parse(
        self,
        registry: &FactCollectorRegistry,
        path: &RootRelativePath,
        language: Language,
    ) -> bool {
        registry.needs_deep_parse(path, language)
            || match self {
                CollectorPass::Forced(name) => registry.collectors().iter().any(|c| {
                    c.name() == name
                        && c.languages().contains(&language)
                        && c.ast_requirement() == AstRequirement::FullAst
                }),
                _ => false,
            }
    }
}

fn collect_matching(
    collector: &dyn FactCollector,
    pass: CollectorPass<'_>,
    ctx: &CollectorContext<'_>,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> Option<CollectorOutput> {
    if !pass.selects(collector, ctx.path) {
        return None;
    }
    #[allow(clippy::disallowed_methods)]
    let output = collector.collect(ctx, interner, diagnostics);
    Some(output)
}

/// Size in bytes above which a file is included without parsing.
///
/// Files above this limit are leaf nodes with a content hash but no imports or
/// exports. JavaScript, TypeScript, Python and Rust sources use [`MAX_TYPESCRIPT_PARSE_SIZE`]
/// unless a collector claims them as bundled output.
pub(crate) const MAX_PARSE_SIZE: usize = 100 * 1024;

/// Size in bytes above which a JavaScript, TypeScript, Python or Rust source is not parsed.
pub const MAX_TYPESCRIPT_PARSE_SIZE: usize = 2 * 1024 * 1024;

/// Depth of the syntax tree above which a Rust source is not analysed.
///
/// The Rust parser and the Rust collectors walk a deep tree with an explicit stack, so a
/// file above this depth keeps its imports, exports and annotations. The test detection
/// cannot tell the tests of such a file apart, so the file gets an
/// [`ErrorCode::OversizedFile`] diagnostic and the [`RUST_OVERSIZED`] annotation. A consumer
/// treats the file as one that can hold tests.
pub const MAX_RUST_SYNTAX_DEPTH: usize = 512;

fn exceeds_syntax_depth(tree: &tree_sitter::Tree, limit: usize) -> bool {
    let mut cursor = tree.walk();
    let mut depth = 0usize;
    loop {
        if depth > limit {
            return true;
        }
        if cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return false;
            }
            depth -= 1;
        }
    }
}

fn source_parse_limit(
    language: Language,
    rel_path: &RootRelativePath,
    registry: &FactCollectorRegistry,
) -> usize {
    let has_large_limit =
        language.is_typescript_family() || language.is_python() || language.is_rust();
    if has_large_limit && !registry.needs_oversized_file_collect(rel_path) {
        MAX_TYPESCRIPT_PARSE_SIZE
    } else {
        MAX_PARSE_SIZE
    }
}

/// Pushes an [`ErrorCode::OversizedFile`] diagnostic when `size` is above the parse limit.
///
/// Files that a collector claims through `oversized_file_filter` get no diagnostic.
pub(crate) fn report_oversized_file(
    language: Language,
    rel_path: &RootRelativePath,
    size: u64,
    registry: &FactCollectorRegistry,
    diagnostics: &mut DiagnosticBag,
) {
    let parse_limit = source_parse_limit(language, rel_path, registry);
    if size > parse_limit as u64 && !registry.needs_oversized_file_collect(rel_path) {
        let rel_str = rel_path.as_str();
        diagnostics.push(
            Diagnostic::new(
                ErrorCode::OversizedFile,
                format!(
                    "included {rel_str} without parsing ({size} bytes exceeds {parse_limit} byte parse threshold)"
                ),
            )
            .with_file(rel_str.to_owned()),
        );
    }
}

/// Extracts a [`FileFact`] from a single file.
///
/// Returns `None` when the file should not be analyzed — either because it is
/// not a supported source file or data file with a matching collector, the path
/// is outside the project root, or the VFS cannot read it (in the last case an
/// [`ErrorCode::IoError`] diagnostic is also pushed).
/// A Python file or a doctest text file with a prompt that is not valid UTF-8 gets the same
/// diagnostic and an opaque fact with [`PYTHON_OVERSIZED`], so the taint step selects it.
///
/// Files above their parse limit ([`MAX_PARSE_SIZE`], or
/// [`MAX_TYPESCRIPT_PARSE_SIZE`] for JavaScript, TypeScript, Python and Rust sources) are
/// included as leaf nodes: they get a content hash for change detection but
/// have empty `imports` and `exports`.
/// An [`ErrorCode::OversizedFile`] diagnostic is pushed and `Some(FileFact)`
/// is returned.
///
/// JSON and TOML data files (`FileCategory::Data(DataLanguage::Json)` and
/// `FileCategory::Data(DataLanguage::Toml)`) are processed when at least one
/// registered collector's [`data_file_filter`] matches the path. The file is
/// read and parsed into a `serde_json::Value` (TOML is first deserialised then
/// round-tripped through serde_json), and passed to matching collectors as
/// `AstContext::Json`. If the file is malformed, a diagnostic is pushed and
/// `None` is returned.
///
/// [`data_file_filter`]: crate::custom::traits::FactCollector::data_file_filter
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
///   can use [`soll_core::MemoryFs`] without touching the real disk.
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
    extract_file_fact_in_pass(
        path,
        root,
        file_id,
        interner,
        vfs,
        diagnostics,
        registry,
        CollectorPass::Source,
    )
}

/// Extracts a [`FileFact`] like [`extract_file_fact`], and runs the collector `forced_collector` on any path.
///
/// The collector named `forced_collector` runs even when the path is outside its
/// `file_filter`. A collector with another name runs only on the files that match its
/// `file_filter`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_file_fact_forcing_collector(
    path: &Path,
    root: &Path,
    file_id: FileId,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
    forced_collector: &str,
) -> Option<FileFact> {
    extract_file_fact_in_pass(
        path,
        root,
        file_id,
        interner,
        vfs,
        diagnostics,
        registry,
        CollectorPass::Forced(forced_collector),
    )
}

#[allow(clippy::too_many_arguments)]
fn extract_file_fact_in_pass(
    path: &Path,
    root: &Path,
    file_id: FileId,
    interner: &mut Interner,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
    source_pass: CollectorPass<'_>,
) -> Option<FileFact> {
    // Step 1: compute the root-relative path. GHA path classification depends on
    // the root-relative form (e.g. `.github/workflows/ci.yml`), so we derive it
    // before calling `FileCategory::from_path`. Paths outside the project root
    // are rejected here without a diagnostic — callers may legitimately pass any
    // path from a directory walk.
    let rel_path = RootRelativePath::from_absolute(path, root)?;
    let rel_path_as_std = std::path::Path::new(rel_path.as_str());

    // Step 2: classify the file using the root-relative path so that GHA path
    // patterns (which are anchored at the repo root) are recognised correctly.
    // Only supported source languages are analysed; anything else is skipped silently.
    // Exception: JSON data files are processed when a registered collector's
    // data_file_filter matches — see step 3a below.
    let category = FileCategory::from_path(rel_path_as_std);

    // Step 2a: handle JSON and TOML data files before the source-language
    // dispatch. If any collector has a data_file_filter matching this path we
    // process the file; otherwise we fall through to return None alongside
    // other unsupported file types, preserving backwards compatibility.
    if matches!(
        category,
        FileCategory::Data(DataLanguage::Json) | FileCategory::Data(DataLanguage::Toml)
    ) && registry.needs_data_file_parse(&rel_path)
    {
        return extract_data_file(
            path,
            &rel_path,
            category,
            file_id,
            vfs,
            diagnostics,
            registry,
            interner,
        );
    }

    if !matches!(category, FileCategory::Source(_)) && is_doctest_text(rel_path.as_str()) {
        return extract_doctest_text(
            path,
            rel_path,
            file_id,
            interner,
            vfs,
            diagnostics,
            registry,
        );
    }

    if let Some(fact) =
        crate::stylesheet::extract_stylesheet_file(path, rel_path.clone(), category, file_id, vfs)
    {
        return Some(fact);
    }

    if category == FileCategory::Config && is_css_path(rel_path.as_str()) {
        return extract_css_file(path, rel_path, category, file_id, interner, vfs);
    }

    let language = match category {
        FileCategory::Source(lang)
            if lang.is_typescript_family()
                || lang.is_kotlin()
                || lang.is_php()
                || lang.is_rust()
                || lang.is_python()
                || lang.is_gha() =>
        {
            lang
        }
        // Non-source or non-supported-language files have no import graph;
        // skip without a diagnostic.
        _ => return None,
    };

    // Step 3: check file size before reading. Oversized files (bundled output
    // like dist/index.js) are included as leaf nodes with a content hash but
    // are not parsed for imports. This lets them participate in change detection
    // (their hash changes when the file changes) without spending CPU on parsing.
    match vfs.file_size(path) {
        Ok(size) if size > source_parse_limit(language, &rel_path, registry) as u64 => {
            report_oversized_file(language, &rel_path, size, registry, diagnostics);
            let collector_expects_oversized = registry.needs_oversized_file_collect(&rel_path);
            // Read the file to compute a content hash for change detection.
            // Even though we skip parsing, the hash allows BFS propagation to
            // fire when this file's content changes (e.g. a rebuilt dist/index.js).
            let content = match vfs.read_to_string(path) {
                Ok(s) => s,
                Err(_) if language.is_python() => {
                    return opaque_python_fact_of_bytes(path, &rel_path, file_id, vfs)
                }
                Err(_) => return None,
            };
            let content_hash = ContentHash::from_bytes(content.as_bytes());

            // Run collectors that opted into oversized file processing.
            // Only pass the first 4KB to collectors — they only need the header
            // region, not the entire multi-megabyte dist file.
            let mut annotations = Annotations::new();
            if collector_expects_oversized {
                let budget = content.len().min(4096);
                let prefix = &content[..budget];
                let ctx = CollectorContext {
                    ast: AstContext::None,
                    source: prefix,
                    path: &rel_path,
                    file_id,
                    imports: &[],
                };
                for collector in registry.collectors() {
                    if let Some(output) = collect_matching(
                        collector.as_ref(),
                        CollectorPass::Oversized,
                        &ctx,
                        interner,
                        diagnostics,
                    ) {
                        annotations.merge(output.annotations);
                        // Note: import_actions are ignored for oversized files
                        // (they have no parsed imports to modify).
                    }
                }
            }
            if language.is_python() {
                annotations.set(&PYTHON_OVERSIZED, &true);
            }
            if language.is_rust() {
                annotations.set(&RUST_OVERSIZED, &true);
            }

            return Some(FileFact {
                file_id,
                path: rel_path,
                category,
                content_hash,
                parsed: soll_parser::types::ParsedFile {
                    file_id,
                    imports: vec![],
                    exports: vec![],
                    annotations: soll_core::annotations::Annotations::new(),
                },
                annotations,
            });
        }
        Ok(_) => {}
        Err(err) => {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::IoError,
                    format!("cannot stat {}: {}", path.display(), err),
                )
                .with_file(path.to_string_lossy().into_owned()),
            );
            return None;
        }
    }

    // Step 4: read the file content. An I/O failure is a real error (the file
    // was expected to exist) so we record a diagnostic and return None.
    let content = match vfs.read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            let opaque = language
                .is_python()
                .then(|| opaque_python_fact_of_bytes(path, &rel_path, file_id, vfs))
                .flatten();
            if opaque.is_some() {
                report_non_utf8_file(&rel_path, diagnostics);
            } else {
                diagnostics.push(read_failure(&rel_path, &err));
            }
            return opaque;
        }
    };

    // Step 5: hash the content for incremental cache invalidation.
    let content_hash = ContentHash::from_bytes(content.as_bytes());

    // Step 5b (Kotlin): Kotlin files use tree-sitter-kotlin via KotlinParser.
    // No oxc-based collectors for Kotlin yet, so skip the re-parse step.
    if matches!(language, Language::Kotlin) {
        let kotlin_parser = soll_parser::KotlinParser;
        let parsed = soll_parser::traits::LanguageParser::parse(
            &kotlin_parser,
            &content,
            &rel_path,
            file_id,
            interner,
            diagnostics,
        );
        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed,
            annotations: Annotations::new(),
        });
    }

    if matches!(language, Language::Python) {
        let mut parsed = soll_parser::traits::LanguageParser::parse(
            &soll_parser::PythonParser,
            &content,
            &rel_path,
            file_id,
            interner,
            diagnostics,
        );
        parsed
            .imports
            .extend(doctest_imports(&content, &rel_path, file_id, interner));
        let annotations = fact_annotations(&parsed.annotations, &content, rel_path.as_str());
        report_non_literal_specifiers(&annotations, rel_path.as_str(), diagnostics);
        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed,
            annotations,
        });
    }

    // Step 5c (PHP): PHP files use the lightweight custom lexer via PhpParser
    // for import extraction. Deep AST parsing via php-rs-parser runs only when
    // a registered collector needs it for this specific file (file-matching).
    if matches!(language, Language::Php) {
        let php_parser = soll_parser::PhpParser;
        let mut parsed = soll_parser::traits::LanguageParser::parse(
            &php_parser,
            &content,
            &rel_path,
            file_id,
            interner,
            diagnostics,
        );

        let mut annotations = parsed.annotations.clone();

        // Run PHP-aware collectors if any are registered for this file.
        // The collector context uses a placeholder TypeScript AST since PHP
        // collectors read ctx.source directly rather than the OXC AST.
        if source_pass.needs_deep_parse(registry, &rel_path, language) {
            let allocator = oxc_allocator::Allocator::default();
            let empty_program = oxc_parser::Parser::new(&allocator, "", oxc_span::SourceType::ts())
                .parse()
                .program;

            let ctx = CollectorContext {
                ast: AstContext::TypeScript {
                    program: &empty_program,
                    is_tsx: false,
                },
                source: &content,
                path: &rel_path,
                file_id,
                imports: &parsed.imports,
            };

            let mut merged_actions = HashMap::with_capacity(registry.collectors().len());
            for collector in registry.collectors() {
                if !collector.languages().contains(&language) {
                    continue;
                }
                let Some(output) =
                    collect_matching(collector.as_ref(), source_pass, &ctx, interner, diagnostics)
                else {
                    continue;
                };
                for (specifier, action) in output.import_actions {
                    merged_actions.entry(specifier).or_insert(action);
                }
                annotations.merge(output.annotations);
            }

            apply_import_actions(merged_actions, &mut parsed.imports, interner);
        }

        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed,
            annotations,
        });
    }

    // Step 5d (Rust): Rust files use tree-sitter-rust via RustParser.
    // Collectors that declare Language::Rust run when needs_deep_parse returns true.
    if matches!(language, Language::Rust) {
        let mut ts_parser = tree_sitter::Parser::new();
        ts_parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("tree-sitter-rust grammar must load successfully");
        let tree = ts_parser
            .parse(content.as_bytes(), None)
            .expect("tree-sitter::Parser::parse must return a tree");

        let too_deep = exceeds_syntax_depth(&tree, MAX_RUST_SYNTAX_DEPTH);
        if too_deep {
            let rel_str = rel_path.as_str();
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::OversizedFile,
                    format!(
                        "included {rel_str} without test detection (syntax tree is deeper than {MAX_RUST_SYNTAX_DEPTH} levels)"
                    ),
                )
                .with_file(rel_str.to_owned()),
            );
        }

        let rust_parser = soll_parser::RustParser;
        let mut parsed = soll_parser::traits::LanguageParser::parse(
            &rust_parser,
            &content,
            &rel_path,
            file_id,
            interner,
            diagnostics,
        );

        let mut annotations = parsed.annotations.clone();

        // Run Rust-aware collectors if any registered collector needs AST for
        // this specific file. Re-parse with tree-sitter-rust to obtain the tree.
        if source_pass.needs_deep_parse(registry, &rel_path, language) {
            let ctx = CollectorContext {
                ast: AstContext::Rust { tree: &tree },
                source: &content,
                path: &rel_path,
                file_id,
                imports: &parsed.imports,
            };

            let mut merged_actions = HashMap::with_capacity(registry.collectors().len());
            for collector in registry.collectors() {
                if !collector.languages().contains(&language) {
                    continue;
                }
                let Some(output) =
                    collect_matching(collector.as_ref(), source_pass, &ctx, interner, diagnostics)
                else {
                    continue;
                };
                for (specifier, action) in output.import_actions {
                    merged_actions.entry(specifier).or_insert(action);
                }
                let mut added = output.annotations;
                keep_parser_entries(&annotations, &mut added);
                annotations.merge(added);
            }

            apply_import_actions(merged_actions, &mut parsed.imports, interner);
        }

        if too_deep {
            annotations.set(&RUST_OVERSIZED, &true);
        }

        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed,
            annotations,
        });
    }

    // Step 5e (GitHub Actions): GHA files use serde_yaml via GitHubActionsParser.
    // No oxc-based collectors for GHA; the parser produces annotations for
    // workflow files and file-level imports for composite action files.
    if matches!(language, Language::GitHubActions) {
        let gha_parser = soll_parser::GitHubActionsParser;
        let parsed = soll_parser::traits::LanguageParser::parse(
            &gha_parser,
            &content,
            &rel_path,
            file_id,
            interner,
            diagnostics,
        );
        let annotations = parsed.annotations.clone();
        return Some(FileFact {
            file_id,
            path: rel_path,
            category,
            content_hash,
            parsed,
            annotations,
        });
    }

    // Step 6: determine whether to use the TSX grammar (supports JSX) and
    // whether this is an ambient declaration file (.d.ts) that needs special
    // source type handling to avoid spurious "missing initializer" errors.
    let is_tsx = matches!(
        language,
        Language::TypeScriptReact | Language::JavaScriptReact
    );
    let is_dts = {
        let name = path.to_string_lossy();
        name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts")
    };

    // Step 7: parse the file for imports, exports, and dynamic imports.
    // Record the diagnostic count before parsing so that any diagnostics the
    // parser pushes can be annotated with the root-relative file path. The
    // parser operates on a raw source string and has no knowledge of the file
    // system location, so the caller is responsible for this annotation.
    let diag_count_before = diagnostics.len();
    let mut parsed =
        soll_parser::parse_typescript(&content, file_id, is_tsx, is_dts, interner, diagnostics);
    // Attach the root-relative file path to every diagnostic the parser added.
    let rel_path_str = rel_path.as_str().to_owned();
    for diag in &mut diagnostics.diagnostics_mut()[diag_count_before..] {
        if diag.file.is_none() {
            diag.file = Some(rel_path_str.clone());
        }
    }

    let mut annotations = Annotations::new();
    if soll_parser::ts_parser::has_unscanned_module_statement(&content, &parsed) {
        if let Some(report) =
            recover_unscanned_imports(&content, source_type(is_tsx, is_dts), &mut parsed, interner)
        {
            annotations.set(&INCOMPLETE_PARSE, &report);
            report_incomplete_parse(&annotations, rel_path.as_str(), diagnostics);
        }
    }

    // Step 8: run fact collectors if any registered collector needs deep AST
    // parsing for this specific file. Re-parse with oxc to get the Program AST
    // for collectors. parse_typescript allocates its own arena and drops it
    // before returning, so collectors need their own Allocator + parse pass.
    // The double-parse is intentional and cheap (~15-50 µs per file for oxc).
    //
    // needs_deep_parse() checks each collector's language scope, AST requirement,
    // and optional file filter to decide per-file whether deep parsing is needed.
    if source_pass.needs_deep_parse(registry, &rel_path, language) {
        let allocator = oxc_allocator::Allocator::default();
        let parser_ret = Parser::new(&allocator, &content, source_type(is_tsx, is_dts)).parse();

        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &parser_ret.program,
                is_tsx,
            },
            source: &content,
            path: &rel_path,
            file_id,
            imports: &parsed.imports,
        };

        let mut merged_actions = HashMap::with_capacity(registry.collectors().len() * 2);
        for collector in registry.collectors() {
            let Some(output) =
                collect_matching(collector.as_ref(), source_pass, &ctx, interner, diagnostics)
            else {
                continue;
            };
            for (specifier, action) in output.import_actions {
                merged_actions.entry(specifier).or_insert(action);
            }
            annotations.merge(output.annotations);
        }

        apply_import_actions(merged_actions, &mut parsed.imports, interner);
        report_non_literal_specifiers(&annotations, rel_path.as_str(), diagnostics);
    }

    // Step 9: run collectors whose data_file_filter matches this source file.
    // This allows collectors that operate on raw text (e.g. header extraction)
    // to process normal-sized source files without requiring a full AST.
    // The collector receives AstContext::None and the raw source content.
    if registry.needs_data_file_parse(&rel_path) {
        let ctx = CollectorContext {
            ast: AstContext::None,
            source: &content,
            path: &rel_path,
            file_id,
            imports: &[],
        };
        for collector in registry.collectors() {
            if let Some(output) = collect_matching(
                collector.as_ref(),
                CollectorPass::DataFile,
                &ctx,
                interner,
                diagnostics,
            ) {
                annotations.merge(output.annotations);
            }
        }
    }

    Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash,
        parsed,
        annotations,
    })
}

fn apply_import_actions(
    actions: HashMap<ModuleSpecifier, ImportAction>,
    imports: &mut Vec<ImportRecord>,
    interner: &Interner,
) {
    let mut added: Vec<(Span, ModuleSpecifier)> = Vec::new();
    for (specifier, ImportAction::Add { span }) in actions {
        added.push((span, specifier));
    }
    added.sort_unstable_by(|(left_span, left), (right_span, right)| {
        (left_span.start, left_span.end)
            .cmp(&(right_span.start, right_span.end))
            .then_with(|| left.resolve(interner).cmp(right.resolve(interner)))
    });
    imports.extend(added.into_iter().map(|(span, specifier)| ImportRecord {
        all_specifiers_type: false,
        specifier,
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: true,
        span,
    }));
}

/// Selects the oxc source type for a JavaScript or TypeScript file.
fn source_type(is_tsx: bool, is_dts: bool) -> SourceType {
    if is_tsx {
        SourceType::tsx()
    } else if is_dts {
        SourceType::d_ts()
    } else {
        SourceType::ts()
    }
}

/// Adds the module statements that the import scanner left out of `parsed`
/// and returns what an [`ErrorCode::IncompleteParse`] diagnostic reports.
///
/// The full parser reads `content` and lists the source of each top-level
/// static import and re-export. A statement that `parsed` does not have at
/// the same start offset with the same source is added as an import record,
/// so the graph gets the edge. Text that only looks like an import (in a
/// template literal or a comment) is not in the syntax tree and causes no
/// change. When the full parser cannot read the file, nothing can be
/// recovered and the report says so.
fn recover_unscanned_imports(
    content: &str,
    source_type: SourceType,
    parsed: &mut soll_parser::ParsedFile,
    interner: &mut Interner,
) -> Option<IncompleteParse> {
    let allocator = oxc_allocator::Allocator::default();
    let parser_ret = Parser::new(&allocator, content, source_type).parse();
    if parser_ret.panicked {
        return Some(IncompleteParse::Unreadable);
    }

    let mut scanned: HashSet<(u32, ModuleSpecifier)> = parsed
        .imports
        .iter()
        .map(|import| (import.span.start, import.specifier))
        .collect();
    for export in &parsed.exports {
        match export.kind {
            ExportKind::ReExportNamed { source }
            | ExportKind::ReExportWildcard { source }
            | ExportKind::ReExportNamespace { source, .. } => {
                scanned.insert((export.span.start, source));
            }
            ExportKind::Named | ExportKind::Default => {}
        }
    }

    let mut recovered: Vec<String> = Vec::new();
    let mut first_span: Option<Span> = None;
    for statement in &parser_ret.program.body {
        let (source, statement_span) = match statement {
            Statement::ImportDeclaration(import) => (&import.source, import.span),
            Statement::ExportAllDeclaration(export) => (&export.source, export.span),
            Statement::ExportNamedDeclaration(export) => match &export.source {
                Some(source) => (source, export.span),
                None => continue,
            },
            _ => continue,
        };
        let specifier = ModuleSpecifier::new(interner.intern(source.value.as_str()));
        if scanned.insert((statement_span.start, specifier)) {
            let span = Span {
                start: statement_span.start,
                end: statement_span.end,
            };
            recovered.push(source.value.to_string());
            first_span.get_or_insert(span);
            parsed.imports.push(ImportRecord {
                all_specifiers_type: false,
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: true,
                is_dynamic: false,
                span,
            });
        }
    }

    first_span.map(|first| IncompleteParse::recovered(recovered, first, content))
}

/// Extracts a [`FileFact`] from a JSON or TOML data file by running matching collectors.
///
/// Called from [`extract_file_fact`] when the file is classified as
/// `FileCategory::Data(DataLanguage::Json)` or
/// `FileCategory::Data(DataLanguage::Toml)` and at least one registered
/// collector's [`data_file_filter`] matches `rel_path`.
///
/// Steps:
/// 1. Check file size; oversized files are rejected with a diagnostic.
/// 2. Read the file content via VFS.
/// 3. Parse the content as `serde_json::Value` — JSON files are parsed
///    directly; TOML files are first deserialised into `toml::Value` and then
///    converted via serde so collectors always receive a uniform JSON
///    representation.  A parse failure produces a diagnostic and returns
///    `None`.
/// 4. Build a `CollectorContext` with `AstContext::Json { value: &parsed }`.
/// 5. Run each collector whose `data_file_filter` matches `rel_path`.
/// 6. Return a `FileFact` with empty `ParsedFile` (no imports/exports) and the
///    merged collector annotations.
///
/// Data files cannot modify the import graph (no `import_actions` are applied).
/// Only `annotations` from collector output are collected.
///
/// [`data_file_filter`]: crate::custom::traits::FactCollector::data_file_filter
// The 8 parameters mirror the calling convention of `extract_file_fact`; a
// context struct would require an intermediate allocation for what is already
// an internal helper called in exactly one place.
#[allow(clippy::too_many_arguments)]
fn extract_data_file(
    path: &Path,
    rel_path: &RootRelativePath,
    category: FileCategory,
    file_id: FileId,
    vfs: &dyn Vfs,
    diagnostics: &mut DiagnosticBag,
    registry: &FactCollectorRegistry,
    interner: &mut Interner,
) -> Option<FileFact> {
    // Guard: reject oversized files before reading.
    match vfs.file_size(path) {
        Ok(size) if size > MAX_PARSE_SIZE as u64 => {
            let rel_str = rel_path.as_str();
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::OversizedFile,
                    format!(
                        "skipped {} ({} bytes exceeds {} byte threshold)",
                        rel_str, size, MAX_PARSE_SIZE,
                    ),
                )
                .with_file(rel_str.to_owned()),
            );
            return None;
        }
        Ok(_) => {}
        Err(err) => {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::IoError,
                    format!("cannot stat {}: {}", path.display(), err),
                )
                .with_file(path.to_string_lossy().into_owned()),
            );
            return None;
        }
    }

    // Read the file content.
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

    // Hash the content for cache invalidation.
    let content_hash = ContentHash::from_bytes(content.as_bytes());

    // Parse file content into a serde_json::Value. JSON files are parsed
    // directly; TOML files are first deserialised into toml::Value and then
    // round-tripped through serde_json so collectors always receive a uniform
    // JSON representation.
    let is_toml = matches!(category, FileCategory::Data(DataLanguage::Toml));
    let json_value: serde_json::Value = if is_toml {
        match content.parse::<toml::Value>() {
            Ok(toml_val) => match serde_json::to_value(toml_val) {
                Ok(v) => v,
                Err(err) => {
                    diagnostics.push(
                        Diagnostic::new(
                            ErrorCode::IoError,
                            format!("cannot convert TOML to JSON {}: {}", path.display(), err),
                        )
                        .with_file(rel_path.as_str().to_owned()),
                    );
                    return None;
                }
            },
            Err(err) => {
                diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::IoError,
                        format!("cannot parse TOML {}: {}", path.display(), err),
                    )
                    .with_file(rel_path.as_str().to_owned()),
                );
                return None;
            }
        }
    } else {
        let json_text = if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(soll_core::jsonc::is_jsonc_file_name)
        {
            soll_core::jsonc::strip_jsonc(&content)
        } else {
            std::borrow::Cow::Borrowed(content.as_str())
        };
        match serde_json::from_str(&json_text) {
            Ok(v) => v,
            Err(err) => {
                diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::IoError,
                        format!("cannot parse JSON {}: {}", path.display(), err),
                    )
                    .with_file(rel_path.as_str().to_owned()),
                );
                return None;
            }
        }
    };

    // Build an empty ParsedFile — data files have no imports or exports.
    let parsed = soll_parser::types::ParsedFile {
        file_id,
        imports: Vec::new(),
        exports: Vec::new(),
        annotations: Annotations::new(),
    };

    // Run each collector whose data_file_filter matches this path.
    let ctx = CollectorContext {
        ast: AstContext::Json { value: &json_value },
        source: &content,
        path: rel_path,
        file_id,
        imports: &[],
    };

    let mut annotations = Annotations::new();
    for collector in registry.collectors() {
        let Some(output) = collect_matching(
            collector.as_ref(),
            CollectorPass::DataFile,
            &ctx,
            interner,
            diagnostics,
        ) else {
            continue;
        };
        // Data files have no import graph — discard import_actions.
        annotations.merge(output.annotations);
    }

    Some(FileFact {
        file_id,
        path: rel_path.clone(),
        category,
        content_hash,
        parsed,
        annotations,
    })
}

fn keep_parser_entries(parsed: &Annotations, added: &mut Annotations) {
    for key in [&RUST_KIND, &RUST_CFG] {
        let (Some(entries), Some(mut merged)) = (parsed.get(key), added.get(key)) else {
            continue;
        };
        merged.extend(entries);
        added.set_map(key, &merged);
    }
}

#[cfg(test)]
mod keep_parser_entries_tests {
    use super::*;

    #[test]
    fn a_collector_map_keeps_the_entries_of_the_parser() {
        let map = |name: &str| HashMap::from([(name.to_owned(), "x".to_owned())]);
        for key in [&RUST_KIND, &RUST_CFG] {
            let mut annotations = Annotations::new();
            annotations.set_map(key, &map("parser"));
            let mut added = Annotations::new();
            added.set_map(key, &map("collector"));

            keep_parser_entries(&annotations, &mut added);
            annotations.merge(added);

            let merged = annotations.get(key).expect("map");
            assert!(merged.contains_key("parser") && merged.contains_key("collector"));
        }
    }
}
