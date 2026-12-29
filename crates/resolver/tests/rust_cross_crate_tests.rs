//! Tests for RustResolver cross-crate resolution (RUST-009).
//!
//! Verifies that ExternCrate and ExternCrateDecl kinds look up the first
//! path segment in `workspace_crates`, resolve to `src/lib.rs` or
//! `src/main.rs` when found, and return `External` when not found.
//!
//! Also tests:
//! - MacroUse always returns External (macro crates are never source-resolved)
//! - Unresolved diagnostic when workspace crate dir has no entry point
//! - DepScope documentation: workspace_crates is pre-filtered by caller

use soll_core::{Interner, MemoryFs};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::ResolvedModule;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod rust_cross_crate {
    use super::*;

    // ──────────────────────────────────────────────────────
    // Helpers
    // ──────────────────────────────────────────────────────

    /// Builds a RustResolver with the given workspace crate map.
    fn make_resolver_with_workspace(
        workspace_crates: HashMap<String, PathBuf>,
        dep_scope: DepScope,
    ) -> RustResolver {
        RustResolver::new(
            PathBuf::from("/repo/crates/my_crate/src/lib.rs"),
            PathBuf::from("/repo/crates/my_crate/src"),
            workspace_crates,
            dep_scope,
        )
    }

    /// Extracts the path from a Source result, panicking on anything else.
    fn source_path(result: ResolvedModule) -> PathBuf {
        match result {
            ResolvedModule::Source { path, .. } => path,
            other => panic!("Expected Source, got {:?}", other),
        }
    }

    /// Extracts the package_name from an External result, panicking on anything else.
    fn external_name(result: ResolvedModule) -> String {
        match result {
            ResolvedModule::External { package_name } => package_name,
            other => panic!("Expected External, got {:?}", other),
        }
    }

    // ──────────────────────────────────────────────────────
    // ExternCrate — workspace crate with lib.rs
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_workspace_crate_with_lib_rs_resolves_to_source() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/core/src/lib.rs", "pub struct FileId;");

        let mut workspace = HashMap::new();
        workspace.insert("soll_core".to_string(), PathBuf::from("/repo/crates/core"));

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "soll_core::FileId",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("should resolve to workspace source");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/core/src/lib.rs")
        );
    }

    #[test]
    fn extern_crate_bare_name_resolves_lib_rs() {
        // "soll_core" without sub-path — first segment IS the crate name
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/core/src/lib.rs", "");

        let mut workspace = HashMap::new();
        workspace.insert("soll_core".to_string(), PathBuf::from("/repo/crates/core"));

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "soll_core",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("bare crate name should resolve");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/core/src/lib.rs")
        );
    }

    // ──────────────────────────────────────────────────────
    // ExternCrate — workspace crate with only main.rs (binary crate)
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_workspace_crate_with_only_main_rs_resolves_to_source() {
        let mut vfs = MemoryFs::new();
        // No lib.rs — only main.rs (binary crate)
        vfs.add_file("/repo/crates/bin_crate/src/main.rs", "fn main() {}");

        let mut workspace = HashMap::new();
        workspace.insert(
            "bin_crate".to_string(),
            PathBuf::from("/repo/crates/bin_crate"),
        );

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "bin_crate",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("binary crate should fall back to main.rs");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/bin_crate/src/main.rs")
        );
    }

    // ──────────────────────────────────────────────────────
    // ExternCrate — lib.rs takes priority over main.rs
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_lib_rs_takes_priority_over_main_rs() {
        let mut vfs = MemoryFs::new();
        // Both lib.rs and main.rs exist — lib.rs wins
        vfs.add_file("/repo/crates/dual/src/lib.rs", "pub fn lib_fn() {}");
        vfs.add_file("/repo/crates/dual/src/main.rs", "fn main() {}");

        let mut workspace = HashMap::new();
        workspace.insert("dual".to_string(), PathBuf::from("/repo/crates/dual"));

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "dual",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("lib.rs should win");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/dual/src/lib.rs")
        );
    }

    // ──────────────────────────────────────────────────────
    // ExternCrate — not in workspace → External
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_not_in_workspace_returns_external() {
        let workspace: HashMap<String, PathBuf> = HashMap::new(); // empty
        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        let result = resolver
            .resolve_with_kind(
                "serde::Serialize",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("third-party crate should return External");

        assert_eq!(external_name(result), "serde");
    }

    #[test]
    fn extern_crate_bare_third_party_returns_external() {
        let workspace: HashMap<String, PathBuf> = HashMap::new();
        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        let result = resolver
            .resolve_with_kind(
                "tokio",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("tokio is External");

        assert_eq!(external_name(result), "tokio");
    }

    // ──────────────────────────────────────────────────────
    // ExternCrate — workspace crate has no entry point → Err
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_workspace_crate_missing_entry_point_returns_error() {
        // The workspace_crates map contains the crate but neither lib.rs
        // nor main.rs exists in its src/ directory.
        let vfs = MemoryFs::new(); // no files added

        let mut workspace = HashMap::new();
        workspace.insert(
            "orphan_crate".to_string(),
            PathBuf::from("/repo/crates/orphan"),
        );

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver.resolve_with_kind(
            "orphan_crate",
            Path::new("/repo/crates/my_crate/src/lib.rs"),
            RustImportKind::ExternCrate,
            None,
            &mut interner,
            &vfs,
        );

        assert!(
            result.is_err(),
            "missing entry point should produce UnresolvedImport diagnostic"
        );
    }

    // ──────────────────────────────────────────────────────
    // ExternCrateDecl — same resolution logic as ExternCrate
    // ──────────────────────────────────────────────────────

    #[test]
    fn extern_crate_decl_workspace_crate_resolves_to_source() {
        // `extern crate soll_core;` — ExternCrateDecl kind
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/core/src/lib.rs", "");

        let mut workspace = HashMap::new();
        workspace.insert("soll_core".to_string(), PathBuf::from("/repo/crates/core"));

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "soll_core",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrateDecl,
                None,
                &mut interner,
                &vfs,
            )
            .expect("ExternCrateDecl should resolve to workspace source");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/core/src/lib.rs")
        );
    }

    #[test]
    fn extern_crate_decl_not_in_workspace_returns_external() {
        let workspace: HashMap<String, PathBuf> = HashMap::new();
        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();

        let result = resolver
            .resolve_with_kind(
                "proc_macro",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrateDecl,
                None,
                &mut interner,
                &vfs,
            )
            .expect("unknown extern crate decl should return External");

        assert_eq!(external_name(result), "proc_macro");
    }

    // ──────────────────────────────────────────────────────
    // MacroUse — always External (macros are not source-resolved)
    // ──────────────────────────────────────────────────────

    #[test]
    fn macro_use_always_returns_external_even_when_in_workspace() {
        // Even if the macro crate is in workspace_crates, MacroUse stays External.
        // Macro crates are proc-macro crates and their symbols are not import-graph
        // edges in the same sense — only the Derive/attribute use site matters.
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/my_macros/src/lib.rs", "");

        let mut workspace = HashMap::new();
        workspace.insert(
            "my_macros".to_string(),
            PathBuf::from("/repo/crates/my_macros"),
        );

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "my_macros",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::MacroUse,
                None,
                &mut interner,
                &vfs,
            )
            .expect("MacroUse should return External");

        // MacroUse must return External, not Source, even for workspace crates.
        match result {
            ResolvedModule::External { package_name } => {
                assert_eq!(package_name, "my_macros");
            }
            other => panic!("MacroUse must be External, got {:?}", other),
        }
    }

    // ──────────────────────────────────────────────────────
    // DepScope: workspace_crates is pre-filtered by caller
    //
    // The resolver itself does not filter by DepScope — it just looks up
    // whatever is in workspace_crates. When the caller (reducer) passes only
    // prod deps, dev-only crates are absent and resolve to External.
    // ──────────────────────────────────────────────────────

    #[test]
    fn prod_scope_workspace_contains_only_prod_deps() {
        // Simulate reducer passing only prod deps in workspace_crates.
        // Dev dep "test_helpers" is absent → resolves to External.
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/core/src/lib.rs", "");

        let mut workspace = HashMap::new();
        // Only prod dep included
        workspace.insert("soll_core".to_string(), PathBuf::from("/repo/crates/core"));
        // "test_helpers" (dev dep) intentionally NOT included

        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();

        // Prod dep resolves to Source
        let prod_result = resolver
            .resolve_with_kind(
                "soll_core",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("prod dep should resolve");
        assert!(matches!(prod_result, ResolvedModule::Source { .. }));

        // Dev dep not in map → External
        let dev_result = resolver
            .resolve_with_kind(
                "test_helpers",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("absent crate returns External, not error");
        assert_eq!(external_name(dev_result), "test_helpers");
    }

    #[test]
    fn dev_scope_workspace_may_contain_dev_deps() {
        // Simulate reducer passing both prod + dev deps in workspace_crates
        // when dep_scope is Dev.
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/test_helpers/src/lib.rs", "");

        let mut workspace = HashMap::new();
        workspace.insert(
            "test_helpers".to_string(),
            PathBuf::from("/repo/crates/test_helpers"),
        );

        let resolver = make_resolver_with_workspace(workspace, DepScope::Dev);
        let mut interner = Interner::new();

        let result = resolver
            .resolve_with_kind(
                "test_helpers",
                Path::new("/repo/crates/my_crate/src/lib.rs"),
                RustImportKind::ExternCrate,
                None,
                &mut interner,
                &vfs,
            )
            .expect("dev dep should resolve when workspace_crates includes it");

        assert_eq!(
            source_path(result),
            PathBuf::from("/repo/crates/test_helpers/src/lib.rs")
        );
    }

    // A raw name is the same crate: `r#soll_core` resolves like `soll_core`.
    #[test]
    fn a_raw_crate_name_resolves_to_the_workspace_crate() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/repo/crates/core/src/lib.rs", "pub struct FileId;");
        let mut workspace = HashMap::new();
        workspace.insert("soll_core".to_string(), PathBuf::from("/repo/crates/core"));
        let resolver = make_resolver_with_workspace(workspace, DepScope::Prod);
        let mut interner = Interner::new();
        for kind in [RustImportKind::ExternCrate, RustImportKind::ExternCrateDecl] {
            let result = resolver
                .resolve_with_kind(
                    "r#soll_core::FileId",
                    Path::new("/repo/crates/my_crate/src/lib.rs"),
                    kind,
                    None,
                    &mut interner,
                    &vfs,
                )
                .expect("should resolve to workspace source");
            assert_eq!(
                source_path(result),
                PathBuf::from("/repo/crates/core/src/lib.rs")
            );
        }
    }
}
