//! End-to-end integration tests for tsconfig paths resolution.
//!
//! Exercises the full pipeline: TypeScriptResolver with TsconfigStore
//! against realistic monorepo layouts using MemoryFs.

use std::path::Path;

use filescope_core::interner::Interner;
use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_resolver::tsconfig::TsconfigStore;
use filescope_resolver::types::{Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;

/// Monorepo with a root tsconfig and a source file using `@/` alias.
/// Mimics the most common pattern: Next.js default with `@/*` -> `./*`.
#[test]
fn tsconfig_e2e_nextjs_style_at_alias() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/components/button.tsx",
        "export const Button = () => {};",
    );
    fs.add_file("/repo/apps/web/lib/utils.ts", "export const cn = () => {};");
    fs.add_file("/repo/apps/web/app/page.tsx", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    // Resolve @/components/button from app/page.tsx
    let result = resolver
        .resolve(
            "@/components/button",
            Path::new("/repo/apps/web/app/page.tsx"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/web/components/button.tsx"))
    );

    // Resolve @/lib/utils from app/page.tsx
    let result = resolver
        .resolve(
            "@/lib/utils",
            Path::new("/repo/apps/web/app/page.tsx"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/web/lib/utils.ts"))
    );
}

/// Package-level tsconfig overrides root tsconfig paths.
#[test]
fn tsconfig_e2e_package_overrides_root() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@root/*": ["./shared/*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@web/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/utils.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    // @web/* resolves (nearest tsconfig has it).
    let result = resolver
        .resolve(
            "@web/utils",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/web/utils.ts"))
    );

    // @root/* does NOT resolve (nearest tsconfig doesn't have it).
    let result = resolver
        .resolve(
            "@root/something",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(matches!(result, ResolvedModule::External { .. }));
}

/// Extends chain: package tsconfig inherits baseUrl from root.
#[test]
fn tsconfig_e2e_extends_inherits_paths() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.base.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@shared/*": ["./shared/*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../tsconfig.base.json", "compilerOptions": {} }"#,
    );
    fs.add_file("/repo/shared/utils.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@shared/utils",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    // Resolves relative to parent's baseUrl (repo root).
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/shared/utils.ts"))
    );
}

/// Path alias coexists with workspace packages — alias checked first,
/// workspace package as fallback when alias doesn't match.
#[test]
fn tsconfig_e2e_alias_and_workspace_coexist() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/utils.ts", "export const x = 1;");
    fs.add_file(
        "/repo/packages/logger/src/index.ts",
        "export const log = () => {};",
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let topology = WorkspaceTopology::new(
        Path::new("/repo").to_path_buf(),
        vec![WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: "/repo/packages/logger".into(),
            main_entry: None,
            source_entry: Some("src/index.ts".to_string()),
        }],
    );
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    // Alias resolves.
    let result = resolver
        .resolve(
            "@/utils",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/web/utils.ts"))
    );

    // Workspace package resolves (alias doesn't match @scope/logger).
    let result = resolver
        .resolve(
            "@scope/logger",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/packages/logger/src/index.ts"))
    );
}

/// baseUrl set to "./src" (common pattern).
#[test]
fn tsconfig_e2e_base_url_src() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": "./src", "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/src/components/button.ts",
        "export const Button = () => {};",
    );
    fs.add_file("/repo/src/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@/components/button",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    // baseUrl is ./src, so @/components/button resolves to /repo/src/components/button.ts.
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/src/components/button.ts"))
    );
}

/// Multiple source files in different packages each find their nearest tsconfig.
#[test]
fn tsconfig_e2e_multiple_apps_different_configs() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@web/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/api/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@api/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/utils.ts", "export const x = 1;");
    fs.add_file("/repo/apps/api/handlers.ts", "export const h = () => {};");
    fs.add_file("/repo/apps/web/src/page.ts", "");
    fs.add_file("/repo/apps/api/src/index.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    // Web app uses @web/* alias.
    let result = resolver
        .resolve(
            "@web/utils",
            Path::new("/repo/apps/web/src/page.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/web/utils.ts"))
    );

    // API app uses @api/* alias.
    let result = resolver
        .resolve(
            "@api/handlers",
            Path::new("/repo/apps/api/src/index.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/apps/api/handlers.ts"))
    );

    // Cross-alias doesn't work: @api/* is unknown to web app.
    let result = resolver
        .resolve(
            "@api/handlers",
            Path::new("/repo/apps/web/src/page.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(matches!(result, ResolvedModule::External { .. }));
}

/// Specifier matches path alias but all candidates fail — falls through to external.
#[test]
fn tsconfig_e2e_alias_match_but_file_missing_falls_through() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./src/*"] } } }"#,
    );
    // No file at /repo/src/missing.ts
    fs.add_file("/repo/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    let result = resolver
        .resolve("@/missing", Path::new("/repo/app.ts"), &mut interner, &fs)
        .unwrap();
    assert!(matches!(result, ResolvedModule::External { .. }));
}

/// Multiple candidate paths — first existing file wins.
#[test]
fn tsconfig_e2e_multiple_candidates_first_wins() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./src/*", "./lib/*"] } } }"#,
    );
    // Only exists in lib/, not src/.
    fs.add_file("/repo/lib/utils.ts", "export const x = 1;");
    fs.add_file("/repo/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    let result = resolver
        .resolve("@/utils", Path::new("/repo/app.ts"), &mut interner, &fs)
        .unwrap();
    // Falls through to lib/* since src/* doesn't exist.
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/lib/utils.ts"))
    );
}

/// Path alias pointing to a workspace package source file returns Source, not External.
#[test]
fn tsconfig_e2e_alias_resolves_into_workspace_package() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@pkg/*": ["./packages/core/src/*"] } } }"#,
    );
    fs.add_file("/repo/packages/core/src/utils.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let topology = WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![]);
    let store = TsconfigStore::new();
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, Path::new("/repo").to_path_buf(), store);
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@pkg/utils",
            Path::new("/repo/apps/web/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();
    assert!(
        matches!(result, ResolvedModule::Source { path, .. } if path == Path::new("/repo/packages/core/src/utils.ts"))
    );
}
