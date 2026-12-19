use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::parse_typescript;

const HAS_OTHER_STATEMENTS: AnnotationKey<bool> =
    AnnotationKey::new("ts.has_other_statements", TypeTag::Bool);

struct Dialect {
    file_name: &'static str,
    is_tsx: bool,
}

const DIALECTS: [Dialect; 3] = [
    Dialect {
        file_name: "barrel.ts",
        is_tsx: false,
    },
    Dialect {
        file_name: "barrel.tsx",
        is_tsx: true,
    },
    Dialect {
        file_name: "barrel.js",
        is_tsx: false,
    },
];

fn has_other_statements_in(source: &str, dialect: &Dialect) -> Option<bool> {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(dialect.file_name));
    let parsed = parse_typescript(
        source,
        file_id,
        dialect.is_tsx,
        false,
        &mut interner,
        &mut diagnostics,
    );
    parsed.annotations.get(&HAS_OTHER_STATEMENTS)
}

fn assert_flag_in_every_dialect(source: &str, expected: bool) {
    for dialect in &DIALECTS {
        assert_eq!(
            has_other_statements_in(source, dialect),
            Some(expected),
            "{} for source: {source}",
            dialect.file_name,
        );
    }
}

#[test]
fn re_exports_with_semicolons_and_comments_have_no_other_statements() {
    let source = r#"
// public surface
export { a } from './a';
;
/* block comment */
export * from './b'; ;;
export * as ns from './c'; // trailing comment
/**
 * doc comment
 */
export type { T } from './t';
"#;
    assert_flag_in_every_dialect(source, false);
}

#[test]
fn imports_and_re_exports_only_have_no_other_statements() {
    let source = r#"
import './polyfill';
import type { T } from './t';
export { a } from './a';
export * from './b';
"#;
    assert_flag_in_every_dialect(source, false);
}

#[test]
fn empty_and_comment_only_files_have_no_other_statements() {
    assert_flag_in_every_dialect("", false);
    assert_flag_in_every_dialect("// nothing here\n/* or here */\n", false);
}

#[test]
fn hashbang_line_does_not_set_other_statements() {
    assert_flag_in_every_dialect("#!/usr/bin/env node\nexport * from './a';\n", false);
}

#[test]
fn local_const_sets_other_statements() {
    assert_flag_in_every_dialect("const x = 1;", true);
}

#[test]
fn export_const_sets_other_statements() {
    assert_flag_in_every_dialect("export const x = 1;", true);
}

#[test]
fn export_function_sets_other_statements() {
    assert_flag_in_every_dialect("export function f() { return 1; }", true);
}

#[test]
fn export_default_expression_sets_other_statements() {
    assert_flag_in_every_dialect("export default 42;", true);
}

#[test]
fn export_local_list_sets_other_statements() {
    assert_flag_in_every_dialect("export { a };", true);
}

#[test]
fn import_followed_by_local_export_list_sets_other_statements() {
    assert_flag_in_every_dialect("import { a } from './a';\nexport { a };", true);
}

#[test]
fn side_effect_call_sets_other_statements() {
    assert_flag_in_every_dialect("init();", true);
}

#[test]
fn class_declaration_sets_other_statements() {
    assert_flag_in_every_dialect("class Widget {}", true);
}

#[test]
fn type_alias_and_interface_set_other_statements() {
    assert_flag_in_every_dialect("type Id = string;", true);
    assert_flag_in_every_dialect("interface Shape { sides: number }", true);
    assert_flag_in_every_dialect("export type Id = string;", true);
    assert_flag_in_every_dialect("export interface Shape { sides: number }", true);
}

#[test]
fn local_code_after_a_semicolon_terminated_re_export_sets_other_statements() {
    assert_flag_in_every_dialect(
        "export * from './a';\nconst x = 1;\nexport * from './b';",
        true,
    );
}

#[test]
fn local_code_between_re_exports_without_semicolons_sets_other_statements() {
    assert_flag_in_every_dialect("export * from './a'\ninit()\nexport * from './b'", true);
}

#[test]
fn local_code_nested_in_braces_after_a_re_export_sets_other_statements() {
    assert_flag_in_every_dialect("export * from './a';\nif (flag) { init(); }", true);
}

#[test]
fn dynamic_import_statement_sets_other_statements() {
    assert_flag_in_every_dialect("import('./lazy');", true);
}

#[test]
fn directive_sets_other_statements() {
    assert_flag_in_every_dialect("'use client';\nexport * from './a';", true);
}

#[test]
fn decorated_class_without_export_sets_other_statements() {
    assert_flag_in_every_dialect("@sealed\nclass Widget {}", true);
}

#[test]
fn tsx_component_sets_other_statements() {
    let dialect = Dialect {
        file_name: "barrel.tsx",
        is_tsx: true,
    };
    assert_eq!(
        has_other_statements_in("const App = () => <div>hello</div>;", &dialect),
        Some(true)
    );
}

#[test]
fn js_commonjs_assignment_sets_other_statements() {
    let dialect = Dialect {
        file_name: "barrel.js",
        is_tsx: false,
    };
    assert_eq!(
        has_other_statements_in("module.exports = { a: 1 };", &dialect),
        Some(true)
    );
}
