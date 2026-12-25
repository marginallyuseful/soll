use std::collections::HashMap;
use std::path::{Path, PathBuf};

use soll_core::{Interner, MemoryFs};
use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
use soll_resolver::ResolvedModule;

fn crate_files() -> MemoryFs {
    let mut vfs = MemoryFs::new();
    for path in [
        "/repo/src/lib.rs",
        "/repo/src/a.rs",
        "/repo/src/b.rs",
        "/repo/src/b/inner.rs",
        "/repo/src/x/mod.rs",
        "/repo/src/x/y.rs",
        "/repo/src/x/z.rs",
    ] {
        vfs.add_file(path, "");
    }
    vfs
}

fn resolve(specifier: &str, from: &str, kind: RustImportKind) -> Option<PathBuf> {
    let resolver = RustResolver::new(
        PathBuf::from("/repo/src/lib.rs"),
        PathBuf::from("/repo/src"),
        HashMap::new(),
        DepScope::Prod,
    );
    let mut interner = Interner::new();
    match resolver.resolve_with_kind(
        specifier,
        Path::new(from),
        kind,
        None,
        &mut interner,
        &crate_files(),
    ) {
        Ok(ResolvedModule::Source { path, .. }) => Some(path),
        _ => None,
    }
}

fn file(path: &str) -> Option<PathBuf> {
    Some(PathBuf::from(path))
}

#[test]
fn a_crate_path_to_an_item_resolves_to_the_file_of_its_module() {
    assert_eq!(
        resolve("b::g", "/repo/src/a.rs", RustImportKind::CrateRelative),
        file("/repo/src/b.rs")
    );
}

#[test]
fn a_crate_path_to_an_item_of_a_submodule_resolves_to_the_submodule_file() {
    assert_eq!(
        resolve(
            "b::inner::h",
            "/repo/src/a.rs",
            RustImportKind::CrateRelative
        ),
        file("/repo/src/b/inner.rs")
    );
}

#[test]
fn super_of_a_regular_file_is_the_directory_of_the_file() {
    assert_eq!(
        resolve("b", "/repo/src/a.rs", RustImportKind::SuperRelative),
        file("/repo/src/b.rs")
    );
}

#[test]
fn super_of_a_nested_regular_file_resolves_a_sibling() {
    assert_eq!(
        resolve("z", "/repo/src/x/y.rs", RustImportKind::SuperRelative),
        file("/repo/src/x/z.rs")
    );
}

#[test]
fn super_super_of_a_nested_regular_file_resolves_in_the_crate_root() {
    assert_eq!(
        resolve(
            "super::b::g",
            "/repo/src/x/y.rs",
            RustImportKind::SuperRelative
        ),
        file("/repo/src/b.rs")
    );
}

#[test]
fn super_of_a_mod_rs_file_resolves_in_the_parent_directory() {
    assert_eq!(
        resolve("b::g", "/repo/src/x/mod.rs", RustImportKind::SuperRelative),
        file("/repo/src/b.rs")
    );
}

#[test]
fn a_crate_path_without_a_module_file_resolves_to_the_crate_root() {
    assert_eq!(
        resolve(
            "missing::g",
            "/repo/src/a.rs",
            RustImportKind::CrateRelative
        ),
        file("/repo/src/lib.rs")
    );
}

#[test]
fn super_of_a_regular_file_does_not_resolve_outside_its_parent_module() {
    assert_eq!(
        resolve("b", "/repo/src/x/y.rs", RustImportKind::SuperRelative),
        file("/repo/src/x/mod.rs")
    );
}
