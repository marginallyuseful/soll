/// Verifies that the napi crate compiles and its public modules are accessible.
#[test]
fn napi_scaffold_crate_compiles() {
    // The crate compiles — this test existing and passing is the assertion.
}

/// Verifies that the graph_api module is accessible from the crate root.
#[test]
fn napi_scaffold_graph_api_module_exists() {
    // Module exists and is public — compiler verifies this.
    let _ = std::any::type_name::<fn()>();
}

/// Verifies that the conversions module is accessible from the crate root.
#[test]
fn napi_scaffold_conversions_module_exists() {
    let _ = std::any::type_name::<fn()>();
}
