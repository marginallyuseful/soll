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

use crate::custom::non_literal::report_non_literal_specifiers;
use crate::custom::registry::FactCollectorRegistry;
use crate::custom::traits::{AstContext, CollectorContext, ImportAction};
use crate::python::{
    doctest_imports, fact_annotations, has_python_references, is_doctest_text, PYTHON_OVERSIZED,
};
use crate::types::{ContentHash, FileFact};

/// Gives a text file with doctest examples a Python fact, so the Python reducer adds its edges.
/// The examples get the path refs, sites and reports of the code of a Python file.
/// A file above the Python parse limit, or with no import, path ref or site in its examples, gets no fact.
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
    if vfs.file_size(path).ok()? > limit {
        return None;
    }
    let content = vfs.read_to_string(path).ok()?;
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

/// Size in bytes above which a file is included without parsing.
///
/// Files above this limit are leaf nodes with a content hash but no imports or
/// exports. JavaScript, TypeScript and Python sources use [`MAX_TYPESCRIPT_PARSE_SIZE`]
/// unless a collector claims them as bundled output.
pub(crate) const MAX_PARSE_SIZE: usize = 100 * 1024;

/// Size in bytes above which a JavaScript, TypeScript or Python source is not parsed.
pub const MAX_TYPESCRIPT_PARSE_SIZE: usize = 2 * 1024 * 1024;

fn source_parse_limit(
    language: Language,
    rel_path: &RootRelativePath,
    registry: &FactCollectorRegistry,
) -> usize {
    let has_large_limit = language.is_typescript_family() || language.is_python();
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
///
/// Files above their parse limit ([`MAX_PARSE_SIZE`], or
/// [`MAX_TYPESCRIPT_PARSE_SIZE`] for JavaScript, TypeScript and Python sources) are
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
                    if collector
                        .oversized_file_filter()
                        .is_some_and(|f| f.matches(&rel_path))
                    {
                        let output = collector.collect(&ctx, interner, diagnostics);
                        annotations.merge(output.annotations);
                        // Note: import_actions are ignored for oversized files
                        // (they have no parsed imports to modify).
                    }
                }
            }
            if language.is_python() {
                annotations.set(&PYTHON_OVERSIZED, &true);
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
        if registry.needs_deep_parse(&rel_path, language) {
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
                let output = collector.collect(&ctx, interner, diagnostics);
                for (specifier, action) in output.import_actions {
                    merged_actions
                        .entry(specifier)
                        .and_modify(|existing: &mut ImportAction| {
                            if matches!(action, ImportAction::Remove) {
                                *existing = ImportAction::Remove;
                            }
                        })
                        .or_insert(action);
                }
                annotations.merge(output.annotations);
            }

            for (specifier, action) in merged_actions {
                match action {
                    ImportAction::Add { span } => {
                        parsed.imports.push(soll_parser::types::ImportRecord {
                            specifier,
                            names: vec![],
                            default: None,
                            namespace: None,
                            is_type_only: false,
                            is_side_effect: false,
                            is_dynamic: true,
                            span,
                        });
                    }
                    ImportAction::Remove => {
                        parsed.imports.retain(|imp| imp.specifier != specifier);
                    }
                }
            }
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
        if registry.needs_deep_parse(&rel_path, language) {
            let mut ts_parser = tree_sitter::Parser::new();
            ts_parser
                .set_language(&tree_sitter_rust::LANGUAGE.into())
                .expect("tree-sitter-rust grammar must load successfully");
            let tree = ts_parser
                .parse(content.as_bytes(), None)
                .expect("tree-sitter::Parser::parse must return a tree");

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
                let output = collector.collect(&ctx, interner, diagnostics);
                for (specifier, action) in output.import_actions {
                    merged_actions
                        .entry(specifier)
                        .and_modify(|existing: &mut ImportAction| {
                            if matches!(action, ImportAction::Remove) {
                                *existing = ImportAction::Remove;
                            }
                        })
                        .or_insert(action);
                }
                annotations.merge(output.annotations);
            }

            for (specifier, action) in merged_actions {
                match action {
                    ImportAction::Add { span } => {
                        parsed.imports.push(soll_parser::types::ImportRecord {
                            specifier,
                            names: vec![],
                            default: None,
                            namespace: None,
                            is_type_only: false,
                            is_side_effect: false,
                            is_dynamic: true,
                            span,
                        });
                    }
                    ImportAction::Remove => {
                        parsed.imports.retain(|imp| imp.specifier != specifier);
                    }
                }
            }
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

    if soll_parser::ts_parser::has_unscanned_module_statement(&content, &parsed) {
        recover_unscanned_imports(
            &content,
            source_type(is_tsx, is_dts),
            rel_path.as_str(),
            &mut parsed,
            interner,
            diagnostics,
        );
    }

    // Step 8: run fact collectors if any registered collector needs deep AST
    // parsing for this specific file. Re-parse with oxc to get the Program AST
    // for collectors. parse_typescript allocates its own arena and drops it
    // before returning, so collectors need their own Allocator + parse pass.
    // The double-parse is intentional and cheap (~15-50 µs per file for oxc).
    //
    // needs_deep_parse() checks each collector's language scope, AST requirement,
    // and optional file filter to decide per-file whether deep parsing is needed.
    let mut annotations = Annotations::new();
    if registry.needs_deep_parse(&rel_path, language) {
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

        // Merge import_actions from all collectors. Remove wins over Add
        // when the same specifier appears in multiple collectors.
        let mut merged_actions = HashMap::with_capacity(registry.collectors().len() * 2);
        for collector in registry.collectors() {
            let output = collector.collect(&ctx, interner, diagnostics);
            for (specifier, action) in output.import_actions {
                merged_actions
                    .entry(specifier)
                    .and_modify(|existing: &mut ImportAction| {
                        if matches!(action, ImportAction::Remove) {
                            *existing = ImportAction::Remove;
                        }
                    })
                    .or_insert(action);
            }
            annotations.merge(output.annotations);
        }

        // Apply merged actions to the parsed file.
        for (specifier, action) in merged_actions {
            match action {
                ImportAction::Add { span } => {
                    parsed.imports.push(soll_parser::types::ImportRecord {
                        specifier,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        is_dynamic: true,
                        span,
                    });
                }
                ImportAction::Remove => {
                    parsed.imports.retain(|imp| imp.specifier != specifier);
                }
            }
        }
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
            if collector
                .data_file_filter()
                .is_some_and(|f| f.matches(&rel_path))
            {
                let output = collector.collect(&ctx, interner, diagnostics);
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
/// and reports them with an [`ErrorCode::IncompleteParse`] diagnostic.
///
/// The full parser reads `content` and lists the source of each top-level
/// static import and re-export. A source that `parsed` does not have is
/// added as an import record, so the graph gets the edge. Text that only
/// looks like an import (in a template literal or a comment) is not in the
/// syntax tree and causes no change. When the full parser cannot read the
/// file, nothing can be recovered and the diagnostic says so.
fn recover_unscanned_imports(
    content: &str,
    source_type: SourceType,
    rel_path: &str,
    parsed: &mut soll_parser::ParsedFile,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) {
    let allocator = oxc_allocator::Allocator::default();
    let parser_ret = Parser::new(&allocator, content, source_type).parse();
    if parser_ret.panicked {
        diagnostics.push(
            Diagnostic::new(
                ErrorCode::IncompleteParse,
                "the import scanner did not read all module statements, and the full parser \
                 could not read the file to recover them",
            )
            .with_file(rel_path.to_owned())
            .with_help(INCOMPLETE_PARSE_HELP),
        );
        return;
    }

    let mut scanned: HashSet<ModuleSpecifier> = parsed
        .imports
        .iter()
        .map(|import| import.specifier)
        .collect();
    for export in &parsed.exports {
        match export.kind {
            ExportKind::ReExportNamed { source }
            | ExportKind::ReExportWildcard { source }
            | ExportKind::ReExportNamespace { source, .. } => {
                scanned.insert(source);
            }
            ExportKind::Named | ExportKind::Default => {}
        }
    }

    let mut recovered: Vec<&str> = Vec::new();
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
        if scanned.insert(specifier) {
            let span = Span {
                start: statement_span.start,
                end: statement_span.end,
            };
            recovered.push(source.value.as_str());
            first_span.get_or_insert(span);
            parsed.imports.push(ImportRecord {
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

    if let (Some(first), Some(span)) = (recovered.first(), first_span) {
        let message = if recovered.len() == 1 {
            format!(
                "the import scanner did not read 1 module statement ('{first}'); \
                 the full parser recovered it"
            )
        } else {
            format!(
                "the import scanner did not read {} module statements ('{}'); \
                 the full parser recovered them",
                recovered.len(),
                recovered.join("', '")
            )
        };
        diagnostics.push(
            Diagnostic::new(ErrorCode::IncompleteParse, message)
                .with_file(rel_path.to_owned())
                .with_span(span)
                .with_location(span.start_line_column(content))
                .with_help(INCOMPLETE_PARSE_HELP),
        );
    }
}

/// Help text for an [`ErrorCode::IncompleteParse`] diagnostic.
const INCOMPLETE_PARSE_HELP: &str =
    "the import scanner lost its position in this file, so the affected set can be incomplete; \
     run the full suite for a change to this file and report the source construct";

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
        if collector
            .data_file_filter()
            .is_none_or(|f| !f.matches(rel_path))
        {
            continue;
        }
        let output = collector.collect(&ctx, interner, diagnostics);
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
