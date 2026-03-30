use std::collections::HashMap;
use std::fs;
use tempfile::tempdir;

use filescope_core::vfs::OsFs;
use filescope_core::workspace::WorkspaceTopology;
use filescope_core::{DiagnosticBag, FileId, Interner, ModuleSpecifier, Span};
use filescope_parser::types::{ExportKind, ExportRecord, ExportedName, ParsedFile};
use filescope_resolver::barrel::BarrelResolver;
use filescope_resolver::typescript::TypeScriptResolver;

/// Creates a minimal parsed file with the given exports and no imports.
fn make_parsed_file(file_id: FileId, exports: Vec<ExportRecord>) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports,
        dynamic_imports: vec![],
        test_cases: vec![],
    }
}

fn span() -> Span {
    Span { start: 0, end: 0 }
}

/// Setup: libs/logger/src/index.ts re-exports from ./logger.ts
/// libs/logger/src/logger.ts exports PLogger
#[test]
fn barrel_resolve_barrel_single_level() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // Create files on disk for the resolver.
    fs::create_dir_all(root.join("libs/logger/src")).unwrap();
    fs::write(root.join("libs/logger/src/index.ts"), "").unwrap();
    fs::write(root.join("libs/logger/src/logger.ts"), "").unwrap();

    let mut interner = Interner::new();

    let index_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/index.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    let logger_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/logger.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let logger_spec = ModuleSpecifier::new(interner.intern("./logger"));

    // index.ts: export * from './logger'
    let index_file = make_parsed_file(
        index_id,
        vec![ExportRecord {
            kind: ExportKind::ReExportWildcard {
                source: logger_spec,
            },
            names: vec![],
            is_type_only: false,
            span: span(),
        }],
    );

    // logger.ts: export class PLogger {}
    let plogger_sym = filescope_core::SymbolId::new(interner.intern("PLogger"));
    let logger_file = make_parsed_file(
        logger_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: plogger_sym,
                exported: plogger_sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(index_id, index_file);
    parsed_files.insert(logger_id, logger_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    let sources = barrel.resolve_barrel(index_id, &mut diags);
    assert!(!sources.is_empty());
    assert!(sources.contains(&logger_id));
    assert!(!diags.has_errors());
}

#[test]
fn barrel_resolve_barrel_two_levels() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("libs/env-config/src")).unwrap();
    fs::write(root.join("libs/env-config/src/index.ts"), "").unwrap();
    fs::write(root.join("libs/env-config/src/env-config.ts"), "").unwrap();
    fs::write(root.join("libs/env-config/src/schemas.ts"), "").unwrap();

    let mut interner = Interner::new();

    let index_id = FileId::new(
        interner.intern(
            root.join("libs/env-config/src/index.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    let config_id = FileId::new(
        interner.intern(
            root.join("libs/env-config/src/env-config.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    let schemas_id = FileId::new(
        interner.intern(
            root.join("libs/env-config/src/schemas.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let config_spec = ModuleSpecifier::new(interner.intern("./env-config"));
    let schemas_spec = ModuleSpecifier::new(interner.intern("./schemas"));

    // index.ts: export * from './env-config'; export * from './schemas'
    let index_file = make_parsed_file(
        index_id,
        vec![
            ExportRecord {
                kind: ExportKind::ReExportWildcard {
                    source: config_spec,
                },
                names: vec![],
                is_type_only: false,
                span: span(),
            },
            ExportRecord {
                kind: ExportKind::ReExportWildcard {
                    source: schemas_spec,
                },
                names: vec![],
                is_type_only: false,
                span: span(),
            },
        ],
    );

    let config_sym = filescope_core::SymbolId::new(interner.intern("createEnvConfig"));
    let config_file = make_parsed_file(
        config_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: config_sym,
                exported: config_sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let schema_sym = filescope_core::SymbolId::new(interner.intern("createServiceSchema"));
    let schemas_file = make_parsed_file(
        schemas_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: schema_sym,
                exported: schema_sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(index_id, index_file);
    parsed_files.insert(config_id, config_file);
    parsed_files.insert(schemas_id, schemas_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    let sources = barrel.resolve_barrel(index_id, &mut diags);
    assert_eq!(sources.len(), 2);
    assert!(sources.contains(&config_id));
    assert!(sources.contains(&schemas_id));
}

#[test]
fn barrel_resolve_barrel_cycle_protection() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("libs/cycle/src")).unwrap();
    fs::write(root.join("libs/cycle/src/a.ts"), "").unwrap();
    fs::write(root.join("libs/cycle/src/b.ts"), "").unwrap();

    let mut interner = Interner::new();

    let a_id =
        FileId::new(interner.intern(root.join("libs/cycle/src/a.ts").to_string_lossy().as_ref()));
    let b_id =
        FileId::new(interner.intern(root.join("libs/cycle/src/b.ts").to_string_lossy().as_ref()));

    let b_spec = ModuleSpecifier::new(interner.intern("./b"));
    let a_spec = ModuleSpecifier::new(interner.intern("./a"));

    // a.ts: export * from './b'
    let a_file = make_parsed_file(
        a_id,
        vec![ExportRecord {
            kind: ExportKind::ReExportWildcard { source: b_spec },
            names: vec![],
            is_type_only: false,
            span: span(),
        }],
    );

    // b.ts: export * from './a' (cycle!)
    let b_file = make_parsed_file(
        b_id,
        vec![ExportRecord {
            kind: ExportKind::ReExportWildcard { source: a_spec },
            names: vec![],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(a_id, a_file);
    parsed_files.insert(b_id, b_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    // Should not infinite-loop; returns whatever was found before hitting the cycle.
    let sources = barrel.resolve_barrel(a_id, &mut diags);
    // Both files participate but the cycle is detected.
    assert!(sources.len() <= 2);
}

#[test]
fn barrel_resolve_barrel_no_reexports() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("libs/simple/src")).unwrap();
    fs::write(root.join("libs/simple/src/index.ts"), "").unwrap();

    let mut interner = Interner::new();

    let index_id = FileId::new(
        interner.intern(
            root.join("libs/simple/src/index.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let sym = filescope_core::SymbolId::new(interner.intern("foo"));
    let index_file = make_parsed_file(
        index_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: sym,
                exported: sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(index_id, index_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    let sources = barrel.resolve_barrel(index_id, &mut diags);
    assert!(sources.is_empty());
}

#[test]
fn barrel_resolve_symbol_origin() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("libs/logger/src")).unwrap();
    fs::write(root.join("libs/logger/src/index.ts"), "").unwrap();
    fs::write(root.join("libs/logger/src/logger.ts"), "").unwrap();

    let mut interner = Interner::new();

    let index_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/index.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    let logger_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/logger.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let logger_spec = ModuleSpecifier::new(interner.intern("./logger"));

    // index.ts: export * from './logger'
    let index_file = make_parsed_file(
        index_id,
        vec![ExportRecord {
            kind: ExportKind::ReExportWildcard {
                source: logger_spec,
            },
            names: vec![],
            is_type_only: false,
            span: span(),
        }],
    );

    // logger.ts: export class PLogger {}
    let plogger_sym = filescope_core::SymbolId::new(interner.intern("PLogger"));
    let logger_file = make_parsed_file(
        logger_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: plogger_sym,
                exported: plogger_sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(index_id, index_file);
    parsed_files.insert(logger_id, logger_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    let origin = barrel.resolve_symbol_origin("PLogger", index_id, &mut diags);
    assert_eq!(origin, Some(logger_id));
}

#[test]
fn barrel_resolve_symbol_origin_not_found() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("libs/logger/src")).unwrap();
    fs::write(root.join("libs/logger/src/index.ts"), "").unwrap();
    fs::write(root.join("libs/logger/src/logger.ts"), "").unwrap();

    let mut interner = Interner::new();

    let index_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/index.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    let logger_id = FileId::new(
        interner.intern(
            root.join("libs/logger/src/logger.ts")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let logger_spec = ModuleSpecifier::new(interner.intern("./logger"));

    let index_file = make_parsed_file(
        index_id,
        vec![ExportRecord {
            kind: ExportKind::ReExportWildcard {
                source: logger_spec,
            },
            names: vec![],
            is_type_only: false,
            span: span(),
        }],
    );

    let sym = filescope_core::SymbolId::new(interner.intern("PLogger"));
    let logger_file = make_parsed_file(
        logger_id,
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: sym,
                exported: sym,
            }],
            is_type_only: false,
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(index_id, index_file);
    parsed_files.insert(logger_id, logger_file);

    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);

    let mut barrel = BarrelResolver::new(&parsed_files, &resolver, &mut interner, &OsFs);
    let mut diags = DiagnosticBag::new();

    let origin = barrel.resolve_symbol_origin("NonExistent", index_id, &mut diags);
    assert_eq!(origin, None);
}
