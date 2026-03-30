use filescope_core::{
    Diagnostic, DiagnosticBag, ErrorCode, FileId, InternId, Interner, InternerExt, ModuleSpecifier,
    Span, SymbolId, WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology,
};
use std::path::{Path, PathBuf};

#[test]
fn integration_re_exports_accessible() {
    // Verify all re-exported types are usable from the crate root
    let _span = Span { start: 0, end: 1 };
    let _code = ErrorCode::ParseError;
    let _diag = Diagnostic::new(ErrorCode::IoError, "test");
    let _bag = DiagnosticBag::new();

    let mut interner = Interner::new();
    let id = interner.intern("test");
    let _intern_id = InternId(0);
    let _ = interner.resolve(id);

    let path_id = interner.intern_path(Path::new("test.ts"));
    let _ = interner.resolve(path_id);

    let _file_id = FileId::new(id);
    let _symbol_id = SymbolId::new(id);
    let _specifier = ModuleSpecifier::new(id);

    let _pkg = WorkspacePackage {
        name: "test".into(),
        path: PathBuf::from("test"),
        main_entry: None,
        source_entry: None,
    };
    let _topology = WorkspaceTopology::new(PathBuf::from("/"), vec![]);
}

#[test]
fn integration_end_to_end_workflow() {
    // Simulate a mini workflow: intern strings, create IDs, build topology, collect diagnostics
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    // Intern some file paths
    let file_intern = interner.intern("src/index.ts");
    let file_id = FileId::new(file_intern);
    assert_eq!(file_id.resolve(&interner), "src/index.ts");

    // Intern a symbol
    let sym_intern = interner.intern("PLogger");
    let symbol_id = SymbolId::new(sym_intern);
    assert_eq!(symbol_id.resolve(&interner), "PLogger");

    // Intern a module specifier
    let spec_intern = interner.intern("@scope/logger");
    let specifier = ModuleSpecifier::new(spec_intern);
    assert_eq!(specifier.resolve(&interner), "@scope/logger");

    // Build workspace topology
    let topology = WorkspaceTopology::new(
        PathBuf::from("/repo"),
        vec![WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: PathBuf::from("libs/logger"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        }],
    );
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/logger").is_some());

    // Collect a diagnostic
    diagnostics.push(
        Diagnostic::new(ErrorCode::UnresolvedImport, "cannot find module")
            .with_file("src/index.ts")
            .with_span(Span { start: 0, end: 25 }),
    );
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn integration_workspace_discovery_trait_usable() {
    use filescope_core::vfs::Vfs;
    struct NullDiscovery;
    impl WorkspaceDiscovery for NullDiscovery {
        fn discover(
            &self,
            root: &Path,
            _vfs: &dyn Vfs,
        ) -> Result<WorkspaceTopology, DiagnosticBag> {
            Ok(WorkspaceTopology::new(root.to_path_buf(), vec![]))
        }
    }

    let discovery = NullDiscovery;
    let vfs = filescope_core::vfs::MemoryFs::new();
    let result = discovery.discover(Path::new("/test"), &vfs);
    assert!(result.is_ok());
}
