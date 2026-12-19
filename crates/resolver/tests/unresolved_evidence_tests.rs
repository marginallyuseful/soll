use std::path::{Path, PathBuf};

use soll_core::vfs::MemoryFs;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::{ErrorCode, Interner, LineColumn, Span};
use soll_resolver::import_trace::{ImportSite, ImportTrace, UnresolvedImport, UnresolvedReason};
use soll_resolver::types::{Resolve, ResolvedModule};
use soll_resolver::typescript::{resolve_workspace_import, TypeScriptResolver, WorkspaceImport};

const ROOT: &str = "project";
const MAIN_TS: &str = "project/apps/web/src/main.ts";
const MAIN_SOURCE: &str = r#"import { helper } from "./helper";
import { Button } from "@acme/ui";
import React from "react";
import { Client } from "@acme/api-client/generated/client";
import { manifest } from "../dist/manifest.js";
"#;
const MAIN_SPECIFIERS: [&str; 5] = [
    "./helper",
    "@acme/ui",
    "react",
    "@acme/api-client/generated/client",
    "../dist/manifest.js",
];
const GENERATED_PACKAGE: &str = "@acme/api-client";

fn synthetic_files() -> MemoryFs {
    let mut fs = MemoryFs::new();
    fs.add_file(MAIN_TS, MAIN_SOURCE);
    fs.add_file("project/apps/web/src/helper.ts", "export const helper = 1;");
    fs.add_file(
        "project/packages/ui/package.json",
        r#"{
            "name": "@acme/ui",
            "main": "src/index.ts",
            "exports": { ".": "./src/index.ts", "./extra": "./src/extra.ts" }
        }"#,
    );
    fs.add_file(
        "project/packages/ui/src/index.ts",
        "export const Button = 1;",
    );
    fs.add_file(
        "project/packages/ui/src/extra.ts",
        "export const extra = 2;",
    );
    fs.add_file(
        "project/packages/ui/src/internal/deep.ts",
        "export const deep = 3;",
    );
    fs.add_file(
        "project/packages/api-client/package.json",
        r#"{
            "name": "@acme/api-client",
            "main": "dist/index.js",
            "exports": { ".": "./dist/index.js", "./generated/*": "./generated/*.ts" }
        }"#,
    );
    fs.add_file("project/packages/api-client/schema.json", "{}");
    fs
}

fn synthetic_topology() -> WorkspaceTopology {
    WorkspaceTopology::new(
        PathBuf::from(ROOT),
        vec![
            WorkspacePackage {
                name: "@acme/ui".to_string(),
                path: PathBuf::from("project/packages/ui"),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
            WorkspacePackage {
                name: GENERATED_PACKAGE.to_string(),
                path: PathBuf::from("project/packages/api-client"),
                main_entry: Some("dist/index.js".to_string()),
                source_entry: None,
            },
        ],
    )
}

fn synthetic_workspace() -> (MemoryFs, TypeScriptResolver) {
    let resolver = TypeScriptResolver::new(synthetic_topology(), PathBuf::from(ROOT));
    (synthetic_files(), resolver)
}

fn main_site(specifier: &str) -> ImportSite<'_> {
    let quoted = format!("\"{specifier}\"");
    let at = MAIN_SOURCE
        .find(&quoted)
        .expect("the fixture source imports the specifier");
    let start = MAIN_SOURCE[..at]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let end = MAIN_SOURCE[at..]
        .find('\n')
        .map_or(MAIN_SOURCE.len(), |newline| at + newline);
    ImportSite {
        file: Path::new(MAIN_TS),
        specifier,
        span: Some(Span {
            start: start as u32,
            end: end as u32,
        }),
    }
}

fn site_without_span(specifier: &str) -> ImportSite<'_> {
    ImportSite {
        file: Path::new(MAIN_TS),
        specifier,
        span: None,
    }
}

fn traced_path(trace: ImportTrace) -> PathBuf {
    match trace {
        ImportTrace::Traced { path, .. } => path,
        other => panic!("expected a traced source file, got {other:?}"),
    }
}

#[test]
fn unresolved_evidence_generated_package_subpath_is_untraced() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();
    let site = main_site("@acme/api-client/generated/client");

    let trace = resolver.trace(&site, &mut interner, &fs);

    assert_eq!(
        trace,
        ImportTrace::Untraced(UnresolvedImport {
            file: MAIN_TS.to_string(),
            specifier: "@acme/api-client/generated/client".to_string(),
            span: site.span,
            location: Some(LineColumn { line: 4, column: 1 }),
            reason: UnresolvedReason::WorkspaceSubpathMissing {
                package: GENERATED_PACKAGE.to_string(),
            },
        })
    );
}

#[test]
fn unresolved_evidence_undeclared_workspace_subpath_is_untraced_without_location() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    let trace = resolver.trace(
        &site_without_span("@acme/api-client/undeclared/thing"),
        &mut interner,
        &fs,
    );

    assert_eq!(
        trace,
        ImportTrace::Untraced(UnresolvedImport {
            file: MAIN_TS.to_string(),
            specifier: "@acme/api-client/undeclared/thing".to_string(),
            span: None,
            location: None,
            reason: UnresolvedReason::WorkspaceSubpathMissing {
                package: GENERATED_PACKAGE.to_string(),
            },
        })
    );
}

#[test]
fn unresolved_evidence_workspace_package_without_entry_file_is_untraced() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    let trace = resolver.trace(&site_without_span(GENERATED_PACKAGE), &mut interner, &fs);

    assert_eq!(
        trace,
        ImportTrace::Untraced(UnresolvedImport {
            file: MAIN_TS.to_string(),
            specifier: GENERATED_PACKAGE.to_string(),
            span: None,
            location: None,
            reason: UnresolvedReason::WorkspaceEntryMissing {
                package: GENERATED_PACKAGE.to_string(),
            },
        })
    );
}

#[test]
fn unresolved_evidence_relative_missing_build_output_is_untraced() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();
    let site = main_site("../dist/manifest.js");

    let trace = resolver.trace(&site, &mut interner, &fs);

    assert_eq!(
        trace,
        ImportTrace::Untraced(UnresolvedImport {
            file: MAIN_TS.to_string(),
            specifier: "../dist/manifest.js".to_string(),
            span: site.span,
            location: Some(LineColumn { line: 5, column: 1 }),
            reason: UnresolvedReason::RelativeTargetMissing,
        })
    );
}

#[test]
fn unresolved_evidence_no_source_is_invented_for_a_missing_output() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    for specifier in [
        "@acme/api-client/generated/client",
        GENERATED_PACKAGE,
        "../dist/manifest.js",
    ] {
        resolver.trace(&site_without_span(specifier), &mut interner, &fs);
    }

    for invented in [
        "packages/api-client",
        "packages/api-client/generated/client",
        "packages/api-client/generated/client.ts",
        "packages/api-client/dist/index.js",
        "apps/web/dist/manifest.js",
        "apps/web/dist/manifest.ts",
    ] {
        assert_eq!(
            interner.lookup(invented),
            None,
            "no file id is created for {invented}"
        );
    }
}

#[test]
fn unresolved_evidence_real_external_imports_stay_external() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    for specifier in [
        "react",
        "lodash/merge",
        "@scope/unknown/sub",
        "@acme/ui-kit",
    ] {
        assert_eq!(
            resolver.trace(&site_without_span(specifier), &mut interner, &fs),
            ImportTrace::External {
                package_name: specifier.to_string(),
            }
        );
    }
}

#[test]
fn unresolved_evidence_existing_targets_are_traced_to_their_own_file() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    for (specifier, expected) in [
        ("./helper", "project/apps/web/src/helper.ts"),
        ("@acme/ui", "project/packages/ui/src/index.ts"),
        ("@acme/ui/extra", "project/packages/ui/src/extra.ts"),
        (
            "@acme/ui/src/internal/deep",
            "project/packages/ui/src/internal/deep.ts",
        ),
    ] {
        let trace = resolver.trace(&site_without_span(specifier), &mut interner, &fs);
        assert_eq!(traced_path(trace), PathBuf::from(expected), "{specifier}");
    }
}

#[test]
fn unresolved_evidence_counts_a_fallback_as_untraced_not_as_traced() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();

    let traces: Vec<ImportTrace> = MAIN_SPECIFIERS
        .iter()
        .map(|specifier| resolver.trace(&main_site(specifier), &mut interner, &fs))
        .collect();

    let traced = traces
        .iter()
        .filter(|trace| matches!(trace, ImportTrace::Traced { .. }))
        .count();
    let external = traces
        .iter()
        .filter(|trace| matches!(trace, ImportTrace::External { .. }))
        .count();
    let untraced: Vec<(&str, Option<u32>)> = traces
        .iter()
        .filter_map(ImportTrace::untraced)
        .map(|evidence| {
            (
                evidence.specifier.as_str(),
                evidence.location.map(|location| location.line),
            )
        })
        .collect();

    assert_eq!((traced, external), (2, 1));
    assert_eq!(
        untraced,
        vec![
            ("@acme/api-client/generated/client", Some(4)),
            ("../dist/manifest.js", Some(5)),
        ]
    );
}

#[test]
fn unresolved_evidence_diagnostic_has_file_specifier_and_location() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();
    let site = main_site("@acme/api-client/generated/client");

    let trace = resolver.trace(&site, &mut interner, &fs);
    let diagnostic = trace
        .untraced()
        .expect("the generated subpath is untraced")
        .to_diagnostic();

    assert_eq!(diagnostic.code, ErrorCode::UnresolvedImport);
    assert_eq!(diagnostic.file.as_deref(), Some(MAIN_TS));
    assert_eq!(diagnostic.span, site.span);
    assert_eq!(diagnostic.location, Some(LineColumn { line: 4, column: 1 }));
    assert!(
        diagnostic
            .message
            .contains("'@acme/api-client/generated/client'"),
        "{}",
        diagnostic.message
    );
    assert!(
        diagnostic.message.contains("'@acme/api-client'"),
        "{}",
        diagnostic.message
    );
    assert!(diagnostic.help.is_some());
}

#[test]
fn unresolved_evidence_resolve_reports_a_workspace_miss_as_an_error() {
    let (fs, resolver) = synthetic_workspace();
    let mut interner = Interner::new();
    let from = Path::new(MAIN_TS);

    for specifier in [
        "@acme/api-client/generated/client",
        GENERATED_PACKAGE,
        "../dist/manifest.js",
    ] {
        let diagnostic = resolver
            .resolve(specifier, from, &mut interner, &fs)
            .expect_err(specifier);
        assert_eq!(diagnostic.code, ErrorCode::UnresolvedImport, "{specifier}");
        assert_eq!(diagnostic.file.as_deref(), Some(MAIN_TS), "{specifier}");
        assert!(
            diagnostic.message.contains(&format!("'{specifier}'")),
            "{}",
            diagnostic.message
        );
    }

    assert_eq!(
        resolver.resolve("react", from, &mut interner, &fs).unwrap(),
        ResolvedModule::External {
            package_name: "react".to_string(),
        }
    );
}

#[test]
fn unresolved_evidence_workspace_import_separates_miss_from_external() {
    let fs = synthetic_files();
    let topology = &synthetic_topology();
    let mut interner = Interner::new();
    let root = Path::new(ROOT);

    assert_eq!(
        resolve_workspace_import("react", topology, root, &mut interner, &fs, None),
        None
    );
    assert_eq!(
        resolve_workspace_import(
            "@scope/unknown/sub",
            topology,
            root,
            &mut interner,
            &fs,
            None
        ),
        None
    );
    assert_eq!(
        resolve_workspace_import(
            "@acme/api-client/generated/client",
            topology,
            root,
            &mut interner,
            &fs,
            None
        ),
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceSubpathMissing {
                package: GENERATED_PACKAGE.to_string(),
            }
        ))
    );
    assert_eq!(
        resolve_workspace_import(GENERATED_PACKAGE, topology, root, &mut interner, &fs, None),
        Some(WorkspaceImport::Missing(
            UnresolvedReason::WorkspaceEntryMissing {
                package: GENERATED_PACKAGE.to_string(),
            }
        ))
    );
    match resolve_workspace_import("@acme/ui/extra", topology, root, &mut interner, &fs, None) {
        Some(WorkspaceImport::Source { path, file_id }) => {
            assert_eq!(path, PathBuf::from("project/packages/ui/src/extra.ts"));
            assert_eq!(
                Some(file_id.0),
                interner.lookup("packages/ui/src/extra.ts"),
                "the file id is root-relative"
            );
        }
        other => panic!("expected a source file, got {other:?}"),
    }
}
