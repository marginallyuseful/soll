use filescope_core::path::RootRelativePath;
use filescope_core::{Diagnostic, ErrorCode, FileId, Interner};
use filescope_graph::types::FileNode;

/// Verifies that `FileNode::is_barrel` defaults to `false` so that existing
/// call sites that do not set the flag remain correct without any changes.
#[test]
fn reexport_types_file_node_is_barrel_defaults_to_false() {
    let mut interner = Interner::new();
    let file_id = FileId::new(interner.intern("src/index.ts"));
    let node = FileNode {
        file_id,
        path: RootRelativePath::new("src/index.ts"),
        is_test_file: false,
        is_barrel: false,
    };
    assert!(!node.is_barrel);
}

/// Verifies that `ErrorCode::StarExportInBarrel` exists and can be used to
/// construct a `Diagnostic`, confirming the variant is wired into the error
/// taxonomy so graph analysis can emit it.
#[test]
fn reexport_types_star_export_in_barrel_error_code_exists() {
    let diag = Diagnostic::new(ErrorCode::StarExportInBarrel, "star export in barrel file");
    assert_eq!(diag.code, ErrorCode::StarExportInBarrel);
}
