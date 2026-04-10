//! Tests for tsconfig paths integration into TypeScriptResolver.

use std::path::Path;

use filescope_core::interner::Interner;
use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_resolver::tsconfig::TsconfigStore;
use filescope_resolver::types::{Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;

fn empty_topology() -> WorkspaceTopology {
    WorkspaceTopology::new(Path::new("/repo").to_path_buf(), vec![])
}

#[test]
fn tsconfig_resolver_path_alias_resolves_to_source() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/utils.ts", "export const x = 1;");
    fs.add_file("/repo/src/app.ts", "import { x } from '@/src/utils';");

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@/src/utils",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("/repo/src/utils.ts"));
        }
        other => panic!("expected Source, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_alias_with_extension_probing() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/components/button.tsx",
        "export const Button = () => {};",
    );
    fs.add_file(
        "/repo/src/page.tsx",
        "import { Button } from '@/components/button';",
    );

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@/components/button",
            Path::new("/repo/src/page.tsx"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("/repo/components/button.tsx"));
        }
        other => panic!("expected Source, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_alias_with_index_probing() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/components/index.ts", "export const x = 1;");
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@/components",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("/repo/components/index.ts"));
        }
        other => panic!("expected Source, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_no_match_falls_through_to_workspace() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/packages/logger/src/index.ts",
        "export const log = () => {};",
    );
    fs.add_file(
        "/repo/packages/logger/package.json",
        r#"{ "name": "@scope/logger" }"#,
    );
    fs.add_file("/repo/src/app.ts", "");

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

    let result = resolver
        .resolve(
            "@scope/logger",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("/repo/packages/logger/src/index.ts"));
        }
        other => panic!("expected Source from workspace, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_no_match_falls_through_to_external() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    let result = resolver
        .resolve("lodash", Path::new("/repo/src/app.ts"), &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::External { package_name } => {
            assert_eq!(package_name, "lodash");
        }
        other => panic!("expected External, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_relative_imports_bypass_paths() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/utils.ts", "export const x = 1;");
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    let result = resolver
        .resolve("./utils", Path::new("/repo/src/app.ts"), &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("/repo/src/utils.ts"));
        }
        other => panic!("expected Source, got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_none_store_backward_compatible() {
    let mut fs = MemoryFs::new();
    fs.add_file("/repo/src/utils.ts", "export const x = 1;");
    fs.add_file("/repo/src/app.ts", "");

    let resolver = TypeScriptResolver::new(empty_topology(), Path::new("/repo").to_path_buf());
    let mut interner = Interner::new();

    // Without tsconfig store, unresolved bare specifier falls through to External.
    let result = resolver
        .resolve(
            "@/src/utils",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::External { package_name } => {
            assert_eq!(package_name, "@/src/utils");
        }
        other => panic!("expected External (no tsconfig store), got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_candidate_not_found_falls_through() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    // The target file does NOT exist.
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    let mut interner = Interner::new();

    // Pattern matches but file doesn't exist — should fall through to External.
    let result = resolver
        .resolve(
            "@/nonexistent",
            Path::new("/repo/src/app.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::External { package_name } => {
            assert_eq!(package_name, "@/nonexistent");
        }
        other => panic!("expected External (no file found), got {other:?}"),
    }
}

#[test]
fn tsconfig_resolver_trait_object_safety() {
    let store = TsconfigStore::new();
    let resolver = TypeScriptResolver::with_tsconfig(
        empty_topology(),
        Path::new("/repo").to_path_buf(),
        store,
    );
    // Verify it can be used as a trait object.
    let _boxed: Box<dyn Resolve> = Box::new(resolver);
}
