//! Integration tests for the lightweight custom TypeScript import parser.
//!
//! Mirrors the cases in `import_tests.rs` but calls `ts_parser::parse_typescript`.
//! Dynamic import tests assert no `ImportRecord` has `is_dynamic = true`.

use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::ts_parser::parse_typescript;

fn parse(source: &str) -> (soll_parser::ParsedFile, Interner) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );
    (parsed, interner)
}

// === Named imports ===

#[test]
fn import_parser_named_import_single() {
    let (parsed, interner) = parse("import { PLogger } from '@scope/logger';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert_eq!(imp.specifier.resolve(&interner), "@scope/logger");
    assert_eq!(imp.names.len(), 1);
    assert_eq!(imp.names[0].local.resolve(&interner), "PLogger");
    assert_eq!(imp.names[0].imported.resolve(&interner), "PLogger");
    assert!(imp.default.is_none());
    assert!(imp.namespace.is_none());
    assert!(!imp.is_type_only);
    assert!(!imp.is_side_effect);
}

#[test]
fn import_parser_named_import_multiple() {
    let (parsed, interner) =
        parse("import { createEnvConfig, z, createServiceSchema } from '@scope/env-config';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert_eq!(imp.specifier.resolve(&interner), "@scope/env-config");
    assert_eq!(imp.names.len(), 3);
    assert_eq!(imp.names[0].local.resolve(&interner), "createEnvConfig");
    assert_eq!(imp.names[1].local.resolve(&interner), "z");
    assert_eq!(imp.names[2].local.resolve(&interner), "createServiceSchema");
}

#[test]
fn import_parser_named_import_with_alias() {
    let (parsed, interner) = parse("import { foo as bar } from './module';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert_eq!(imp.names.len(), 1);
    assert_eq!(imp.names[0].local.resolve(&interner), "bar");
    assert_eq!(imp.names[0].imported.resolve(&interner), "foo");
}

// === Default imports ===

#[test]
fn import_parser_default_import() {
    let (parsed, interner) = parse("import myModule from './module';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.default.is_some());
    assert_eq!(imp.default.unwrap().resolve(&interner), "myModule");
    assert!(imp.names.is_empty());
    assert!(imp.namespace.is_none());
    assert_eq!(imp.specifier.resolve(&interner), "./module");
}

// === Namespace imports ===

#[test]
fn import_parser_namespace_import() {
    let (parsed, interner) = parse("import * as core from '@actions/core';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.namespace.is_some());
    assert_eq!(imp.namespace.unwrap().resolve(&interner), "core");
    assert!(imp.names.is_empty());
    assert!(imp.default.is_none());
    assert_eq!(imp.specifier.resolve(&interner), "@actions/core");
}

// === Combined imports ===

#[test]
fn import_parser_combined_import_default_and_named() {
    let (parsed, interner) = parse("import React, { useState, useEffect } from 'react';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.default.is_some());
    assert_eq!(imp.default.unwrap().resolve(&interner), "React");
    assert_eq!(imp.names.len(), 2);
    assert_eq!(imp.names[0].local.resolve(&interner), "useState");
    assert_eq!(imp.names[1].local.resolve(&interner), "useEffect");
    assert_eq!(imp.specifier.resolve(&interner), "react");
}

#[test]
fn import_parser_combined_import_default_and_namespace() {
    let (parsed, interner) = parse("import React, * as ReactAll from 'react';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.default.is_some());
    assert_eq!(imp.default.unwrap().resolve(&interner), "React");
    assert!(imp.namespace.is_some());
    assert_eq!(imp.namespace.unwrap().resolve(&interner), "ReactAll");
    assert_eq!(imp.specifier.resolve(&interner), "react");
}

// === Multiple imports ===

#[test]
fn import_parser_multiple_statements() {
    let source =
        "import { foo } from './a';\nimport { bar } from './b';\nimport { baz } from './c';";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.imports.len(), 3);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./a");
    assert_eq!(parsed.imports[1].specifier.resolve(&interner), "./b");
    assert_eq!(parsed.imports[2].specifier.resolve(&interner), "./c");
}

// === Relative imports ===

#[test]
fn import_parser_relative_paths() {
    let source = "import { logger } from '../logger';\nimport { types } from './types';\nimport { queries } from './queries/pull-request-queries';";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.imports.len(), 3);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "../logger");
    assert_eq!(parsed.imports[1].specifier.resolve(&interner), "./types");
    assert_eq!(
        parsed.imports[2].specifier.resolve(&interner),
        "./queries/pull-request-queries"
    );
}

// === Scoped packages ===

#[test]
fn import_parser_scoped_package() {
    let (parsed, interner) = parse("import { Octokit } from '@octokit/rest';");
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "@octokit/rest"
    );
}

// === Side-effect imports ===

#[test]
fn import_parser_side_effect_import() {
    let (parsed, interner) = parse("import './polyfill';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.is_side_effect);
    assert!(imp.names.is_empty());
    assert!(imp.default.is_none());
    assert!(imp.namespace.is_none());
    assert_eq!(imp.specifier.resolve(&interner), "./polyfill");
}

#[test]
fn import_parser_side_effect_import_double_quotes() {
    let (parsed, interner) = parse(r#"import "./setup";"#);
    assert_eq!(parsed.imports.len(), 1);
    assert!(parsed.imports[0].is_side_effect);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./setup");
}

// === Dynamic imports (always empty) ===

#[test]
fn import_parser_dynamic_imports_always_empty() {
    let source = "import { foo } from './static';\nconst lazy = import('./dynamic');";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./static");
    assert!(!parsed.imports.iter().any(|i| i.is_dynamic));
}

// === Type-only imports ===

#[test]
fn import_parser_type_only_import() {
    let (parsed, interner) = parse("import type { MyType } from './types';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.is_type_only);
    assert_eq!(imp.names.len(), 1);
    assert_eq!(imp.names[0].local.resolve(&interner), "MyType");
    assert_eq!(imp.specifier.resolve(&interner), "./types");
}

#[test]
fn import_parser_type_only_default() {
    let (parsed, interner) = parse("import type Foo from './foo';");
    assert_eq!(parsed.imports.len(), 1);
    let imp = &parsed.imports[0];
    assert!(imp.is_type_only);
    assert!(imp.default.is_some());
    assert_eq!(imp.default.unwrap().resolve(&interner), "Foo");
}

#[test]
fn import_parser_type_only_mixed() {
    let source = "import type { MyType } from './types';\nimport { myValue } from './values';";
    let (parsed, _) = parse(source);
    assert_eq!(parsed.imports.len(), 2);
    assert!(parsed.imports[0].is_type_only);
    assert!(!parsed.imports[1].is_type_only);
}

// === Exports are parsed alongside imports ===

#[test]
fn import_parser_exports_parsed() {
    let source = "import { foo } from './mod';\nexport { foo };\nexport default function bar() {}";
    let (parsed, _) = parse(source);
    assert_eq!(parsed.imports.len(), 1);
    assert!(
        !parsed.exports.is_empty(),
        "should parse at least one export"
    );
}

// === Span tracking ===

#[test]
fn import_parser_span_starts_at_import() {
    let (parsed, _) = parse("import { foo } from './mod';");
    let imp = &parsed.imports[0];
    assert_eq!(imp.span.start, 0);
    assert!(imp.span.end > imp.span.start);
}
