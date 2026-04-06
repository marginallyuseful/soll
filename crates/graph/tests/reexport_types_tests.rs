use filescope_core::annotations::Annotations;
use filescope_core::path::RootRelativePath;
use filescope_core::{Diagnostic, ErrorCode, FileId, Interner};
use filescope_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL_KEY};
use filescope_graph::types::FileNode;

/// Verifies that `FileNode::annotations` defaults to empty so that existing
/// call sites that do not set barrel info remain correct without any changes.
#[test]
fn reexport_types_file_node_annotations_default_empty() {
    let mut interner = Interner::new();
    let file_id = FileId::new(interner.intern("src/index.ts"));
    let node = FileNode {
        file_id,
        path: RootRelativePath::new("src/index.ts"),
        annotations: Annotations::new(),
    };
    assert!(node.annotations.get::<BarrelInfo>(BARREL_KEY).is_none());
}

/// Verifies that `ErrorCode::StarExportInBarrel` exists and can be used to
/// construct a `Diagnostic`, confirming the variant is wired into the error
/// taxonomy so graph analysis can emit it.
#[test]
fn reexport_types_star_export_in_barrel_error_code_exists() {
    let diag = Diagnostic::new(ErrorCode::StarExportInBarrel, "star export in barrel file");
    assert_eq!(diag.code, ErrorCode::StarExportInBarrel);
}
