use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::parse_typescript;
use soll_parser::types::*;

fn parse(source: &str) -> (ParsedFile, Interner, DiagnosticBag) {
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
    (parsed, interner, diagnostics)
}

// === Named exports ===

#[test]
fn named_export_list() {
    let source = r#"
const a = 1;
const b = 2;
export { a, b };
"#;
    let (parsed, interner, _) = parse(source);
    let exports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::Named))
        .collect();
    assert!(!exports.is_empty());
    let exp = exports.last().unwrap();
    assert_eq!(exp.names.len(), 2);
    assert_eq!(exp.names[0].local.resolve(&interner), "a");
    assert_eq!(exp.names[0].exported.resolve(&interner), "a");
    assert_eq!(exp.names[1].local.resolve(&interner), "b");
}

#[test]
fn named_export_with_alias() {
    let source = r#"
const foo = 1;
export { foo as bar };
"#;
    let (parsed, interner, _) = parse(source);
    let exports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::Named))
        .collect();
    assert!(!exports.is_empty());
    let exp = exports.last().unwrap();
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "foo");
    assert_eq!(exp.names[0].exported.resolve(&interner), "bar");
}

// === Inline exports ===

#[test]
fn inline_export_const() {
    let (parsed, interner, _) = parse("export const myValue = 42;");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "myValue");
    assert_eq!(exp.names[0].exported.resolve(&interner), "myValue");
}

#[test]
fn inline_export_function() {
    let (parsed, interner, _) = parse("export function myFunc() {}");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "myFunc");
}

#[test]
fn inline_export_class() {
    let (parsed, interner, _) = parse("export class MyClass {}");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "MyClass");
}

#[test]
fn inline_export_interface() {
    let (parsed, interner, _) = parse("export interface MyInterface {}");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "MyInterface");
}

#[test]
fn inline_export_type_alias() {
    let (parsed, interner, _) = parse("export type MyType = string;");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "MyType");
}

#[test]
fn inline_export_enum() {
    let (parsed, interner, _) = parse("export enum MyEnum { A, B }");
    assert!(!parsed.exports.is_empty());
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "MyEnum");
}

// === Default exports ===

#[test]
fn default_export_expression() {
    let (parsed, _, _) = parse("export default 42;");
    let defaults: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::Default))
        .collect();
    assert_eq!(defaults.len(), 1);
}

#[test]
fn default_export_function() {
    let (parsed, interner, _) = parse("export default function myFunc() {}");
    let defaults: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::Default))
        .collect();
    assert_eq!(defaults.len(), 1);
    let exp = defaults[0];
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "myFunc");
}

#[test]
fn default_export_class() {
    let (parsed, interner, _) = parse("export default class MyClass {}");
    let defaults: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::Default))
        .collect();
    assert_eq!(defaults.len(), 1);
    let exp = defaults[0];
    assert_eq!(exp.names.len(), 1);
    assert_eq!(exp.names[0].local.resolve(&interner), "MyClass");
}

// === Wildcard re-exports ===

#[test]
fn wildcard_reexport() {
    let (parsed, interner, _) = parse("export * from './octokit-provider';");
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportWildcard { .. }))
        .collect();
    assert_eq!(reexports.len(), 1);
    if let ExportKind::ReExportWildcard { source } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./octokit-provider");
    } else {
        panic!("expected ReExportWildcard");
    }
    assert!(reexports[0].names.is_empty());
}

#[test]
fn wildcard_reexport_multiple() {
    let source = r#"
export * from './octokit-provider';
export * from './github-files';
"#;
    let (parsed, interner, _) = parse(source);
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportWildcard { .. }))
        .collect();
    assert_eq!(reexports.len(), 2);
    if let ExportKind::ReExportWildcard { source } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./octokit-provider");
    }
    if let ExportKind::ReExportWildcard { source } = reexports[1].kind {
        assert_eq!(source.resolve(&interner), "./github-files");
    }
}

// === Named re-exports ===

#[test]
fn named_reexport() {
    let (parsed, interner, _) = parse("export { foo, bar } from './module';");
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportNamed { .. }))
        .collect();
    assert_eq!(reexports.len(), 1);
    if let ExportKind::ReExportNamed { source } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./module");
    } else {
        panic!("expected ReExportNamed");
    }
    assert_eq!(reexports[0].names.len(), 2);
    assert_eq!(reexports[0].names[0].local.resolve(&interner), "foo");
    assert_eq!(reexports[0].names[1].local.resolve(&interner), "bar");
}

// === Namespace re-exports ===

#[test]
fn namespace_reexport() {
    let (parsed, interner, _) = parse("export * as Foo from './module';");
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportNamespace { .. }))
        .collect();
    assert_eq!(reexports.len(), 1);
    if let ExportKind::ReExportNamespace { source, namespace } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./module");
        assert_eq!(namespace.resolve(&interner), "Foo");
    } else {
        panic!("expected ReExportNamespace");
    }
    assert!(reexports[0].names.is_empty());
}

#[test]
fn namespace_reexport_type_only() {
    let (parsed, interner, _) = parse("export type * as Types from './types';");
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportNamespace { .. }))
        .collect();
    assert_eq!(reexports.len(), 1);
    assert!(reexports[0].is_type_only);
    if let ExportKind::ReExportNamespace { source, namespace } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./types");
        assert_eq!(namespace.resolve(&interner), "Types");
    } else {
        panic!("expected ReExportNamespace");
    }
}

#[test]
fn namespace_reexport_multiple() {
    let source = r#"
export * as Foo from './foo';
export * as Bar from './bar';
"#;
    let (parsed, interner, _) = parse(source);
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportNamespace { .. }))
        .collect();
    assert_eq!(reexports.len(), 2);
    if let ExportKind::ReExportNamespace { source, namespace } = reexports[0].kind {
        assert_eq!(source.resolve(&interner), "./foo");
        assert_eq!(namespace.resolve(&interner), "Foo");
    }
    if let ExportKind::ReExportNamespace { source, namespace } = reexports[1].kind {
        assert_eq!(source.resolve(&interner), "./bar");
        assert_eq!(namespace.resolve(&interner), "Bar");
    }
}

#[test]
fn named_reexport_with_alias() {
    let (parsed, interner, _) = parse("export { foo as myFoo } from './module';");
    let reexports: Vec<_> = parsed
        .exports
        .iter()
        .filter(|e| matches!(e.kind, ExportKind::ReExportNamed { .. }))
        .collect();
    assert_eq!(reexports.len(), 1);
    assert_eq!(reexports[0].names.len(), 1);
    assert_eq!(reexports[0].names[0].local.resolve(&interner), "foo");
    assert_eq!(reexports[0].names[0].exported.resolve(&interner), "myFoo");
}

#[test]
fn multiple_named_reexports_in_barrel() {
    let source = "export { x } from './a';\nexport { y } from './b';\n";
    let (parsed, interner, _) = parse(source);

    assert_eq!(
        parsed.exports.len(),
        2,
        "should extract 2 re-exports; got {}",
        parsed.exports.len()
    );

    let specs: Vec<String> = parsed
        .exports
        .iter()
        .filter_map(|e| match &e.kind {
            ExportKind::ReExportNamed { source } => Some(source.resolve(&interner).to_string()),
            _ => None,
        })
        .collect();

    assert!(
        specs.contains(&"./a".to_string()),
        "must have ./a; got {:?}",
        specs
    );
    assert!(
        specs.contains(&"./b".to_string()),
        "must have ./b; got {:?}",
        specs
    );
}

#[test]
fn multiline_reexport_barrel_file() {
    // Exact pattern from a real barrel file: single-line re-export followed by
    // a multi-line re-export with trailing comma, then a type-only re-export.
    let source = r#"export { S3Pointer, S3PointerSchema, isS3Pointer, resolveS3Pointer } from './s3-pointer';
export {
  subscribeToGithubEvents,
  GitHubEventBridgeEvent,
  GitHubEventHandler,
  SQSRecordMetadata,
  SubscribeToGithubEventsOptions,
} from './subscribe-to-github-events';
export type { Logger } from '@aws-lambda-powertools/logger';
"#;
    let (parsed, interner, _) = parse(source);

    let reexport_specs: Vec<String> = parsed
        .exports
        .iter()
        .filter_map(|e| match &e.kind {
            ExportKind::ReExportNamed { source } => Some(source.resolve(&interner).to_string()),
            _ => None,
        })
        .collect();

    assert_eq!(
        reexport_specs.len(),
        3,
        "should extract 3 re-exports; got {reexport_specs:?}",
    );
    assert!(
        reexport_specs.contains(&"./s3-pointer".to_string()),
        "must have ./s3-pointer; got {reexport_specs:?}",
    );
    assert!(
        reexport_specs.contains(&"./subscribe-to-github-events".to_string()),
        "must have ./subscribe-to-github-events; got {reexport_specs:?}",
    );
    assert!(
        reexport_specs.contains(&"@aws-lambda-powertools/logger".to_string()),
        "must have @aws-lambda-powertools/logger; got {reexport_specs:?}",
    );
}
