//! Tests that `paths` without `baseUrl` resolve against the directory of the
//! tsconfig that defines them. Expected results match TypeScript 5.9
//! `ts.resolveModuleName` on the same layouts.

use std::path::{Path, PathBuf};

use soll_core::interner::Interner;
use soll_core::vfs::MemoryFs;
use soll_core::workspace::WorkspaceTopology;
use soll_resolver::tsconfig::{parse_tsconfig_paths, TsconfigStore};
use soll_resolver::types::{Resolve, ResolvedModule};
use soll_resolver::typescript::TypeScriptResolver;

fn resolve_source(fs: &MemoryFs, specifier: &str, from: &str) -> Option<PathBuf> {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), vec![]);
    let resolver =
        TypeScriptResolver::with_tsconfig(topology, PathBuf::from("/repo"), TsconfigStore::new());
    let mut interner = Interner::new();
    match resolver
        .resolve(specifier, Path::new(from), &mut interner, fs)
        .unwrap()
    {
        ResolvedModule::Source { path, .. } => Some(path),
        _ => None,
    }
}

#[test]
fn tsconfig_paths_base_url_in_extended_config_resolves_against_that_base_url() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "baseUrl": "./root", "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file("/repo/configs/root/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 2;");
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json" }"#,
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(
        resolved,
        Some(PathBuf::from("/repo/configs/root/lib/util.ts"))
    );
}

#[test]
fn tsconfig_paths_in_extended_config_without_base_url_resolve_against_extended_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file("/repo/configs/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 2;");
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json" }"#,
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(resolved, Some(PathBuf::from("/repo/configs/lib/util.ts")));
}

#[test]
fn tsconfig_paths_in_child_without_base_url_resolve_against_child_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "strict": true } }"#,
    );
    fs.add_file("/repo/configs/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 2;");
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json", "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(resolved, Some(PathBuf::from("/repo/apps/web/lib/util.ts")));
}

#[test]
fn tsconfig_child_paths_override_extended_paths_and_use_child_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "paths": { "@lib/*": ["./lib/*"], "@old/*": ["./old/*"] } } }"#,
    );
    fs.add_file("/repo/configs/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/configs/old/thing.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/newlib/util.ts", "export const x = 2;");
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json", "compilerOptions": { "paths": { "@lib/*": ["./newlib/*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let overridden = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");
    let dropped = resolve_source(&fs, "@old/thing", "/repo/apps/web/src/app.ts");

    assert_eq!(
        overridden,
        Some(PathBuf::from("/repo/apps/web/newlib/util.ts"))
    );
    assert_eq!(dropped, None);
}

#[test]
fn tsconfig_child_paths_use_base_url_from_extended_config() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "baseUrl": "./root" } }"#,
    );
    fs.add_file("/repo/configs/root/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 2;");
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json", "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(
        resolved,
        Some(PathBuf::from("/repo/configs/root/lib/util.ts"))
    );
}

#[test]
fn tsconfig_root_wildcard_paths_extending_nested_base_resolve_against_root() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/scripts/tsconfig.base.json",
        r#"{ "compilerOptions": { "strict": true } }"#,
    );
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "extends": "./scripts/tsconfig.base.json", "compilerOptions": { "paths": { "*": ["./public/*"] } } }"#,
    );
    fs.add_file(
        "/repo/public/app/core/utils/explore.ts",
        "export const x = 1;",
    );
    fs.add_file(
        "/repo/scripts/app/core/utils/explore.ts",
        "export const x = 2;",
    );
    fs.add_file("/repo/public/app/feature/page.ts", "");

    let resolved = resolve_source(
        &fs,
        "app/core/utils/explore",
        "/repo/public/app/feature/page.ts",
    );

    assert_eq!(
        resolved,
        Some(PathBuf::from("/repo/public/app/core/utils/explore.ts"))
    );
}

#[test]
fn tsconfig_parse_paths_in_extended_without_base_url_report_extended_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{ "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../configs/base.json" }"#,
    );

    let parsed = parse_tsconfig_paths(Path::new("/repo/apps/web/tsconfig.json"), &fs).unwrap();

    assert_eq!(parsed.base_url, Path::new("/repo/configs"));
}

#[test]
fn tsconfig_paths_from_grandparent_use_base_url_from_parent() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/grand.json",
        r#"{ "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file(
        "/repo/shared/parent.json",
        r#"{ "extends": "../configs/grand.json", "compilerOptions": { "baseUrl": "./root" } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../shared/parent.json" }"#,
    );
    fs.add_file("/repo/configs/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/shared/lib/util.ts", "export const x = 2;");
    fs.add_file("/repo/shared/root/lib/util.ts", "export const x = 3;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 4;");
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(
        resolved,
        Some(PathBuf::from("/repo/shared/root/lib/util.ts"))
    );
}

#[test]
fn tsconfig_paths_from_parent_use_base_url_from_grandparent() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/grand.json",
        r#"{ "compilerOptions": { "baseUrl": "./root" } }"#,
    );
    fs.add_file(
        "/repo/shared/parent.json",
        r#"{ "extends": "../configs/grand.json", "compilerOptions": { "paths": { "@lib/*": ["./lib/*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "extends": "../../shared/parent.json" }"#,
    );
    fs.add_file("/repo/configs/root/lib/util.ts", "export const x = 1;");
    fs.add_file("/repo/configs/lib/util.ts", "export const x = 2;");
    fs.add_file("/repo/shared/lib/util.ts", "export const x = 3;");
    fs.add_file("/repo/apps/web/lib/util.ts", "export const x = 4;");
    fs.add_file("/repo/apps/web/src/app.ts", "");

    let resolved = resolve_source(&fs, "@lib/util", "/repo/apps/web/src/app.ts");

    assert_eq!(
        resolved,
        Some(PathBuf::from("/repo/configs/root/lib/util.ts"))
    );
}
