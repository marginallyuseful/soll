/// Verifies the resolver crate compiles and all public types are accessible.

#[test]
fn resolver_scaffold_crate_compiles() {
    // If this test compiles, the crate scaffold is valid.
    let _ = std::any::type_name::<filescope_resolver::ResolvedModule>();
    let _ = std::any::type_name::<filescope_resolver::ExportsField>();
    let _ = std::any::type_name::<filescope_resolver::PackageJson>();
}

#[test]
fn resolver_scaffold_resolve_trait_reexported() {
    // The Resolve trait should be accessible and object-safe via the crate root.
    let _ = std::any::type_name::<dyn filescope_resolver::Resolve>();
}

#[test]
fn resolver_scaffold_serde_yaml_available() {
    // Verify serde_yaml is linked (needed for pnpm workspace discovery).
    let value: serde_yaml::Value = serde_yaml::from_str("key: value").unwrap();
    assert!(value.is_mapping());
}
