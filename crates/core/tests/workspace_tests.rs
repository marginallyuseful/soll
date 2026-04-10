use filescope_core::workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology};
use std::path::PathBuf;

#[test]
fn workspace_topology_serde_round_trip() {
    let topology = WorkspaceTopology::new(
        PathBuf::from("/repo"),
        vec![WorkspacePackage {
            name: "pkg-a".to_string(),
            path: PathBuf::from("packages/a"),
            main_entry: Some("packages/a/src/index.ts".to_string()),
            source_entry: None,
        }],
    );
    let json = serde_json::to_string(&topology).unwrap();
    let restored: WorkspaceTopology = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored.find_by_name("pkg-a").unwrap().name, "pkg-a");
}

fn sample_packages() -> Vec<WorkspacePackage> {
    vec![
        WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: PathBuf::from("libs/logger"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/env-config".to_string(),
            path: PathBuf::from("libs/env-config"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/automerge".to_string(),
            path: PathBuf::from("apps/automerge"),
            main_entry: None,
            source_entry: None,
        },
    ]
}

#[test]
fn workspace_topology_new() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), sample_packages());
    assert_eq!(topology.len(), 3);
    assert!(!topology.is_empty());
    assert_eq!(topology.root(), PathBuf::from("/repo"));
}

#[test]
fn workspace_topology_packages() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), sample_packages());
    let pkgs = topology.packages();
    assert_eq!(pkgs.len(), 3);
    assert_eq!(pkgs[0].name, "@scope/logger");
    assert_eq!(pkgs[1].name, "@scope/env-config");
    assert_eq!(pkgs[2].name, "@scope/automerge");
}

#[test]
fn workspace_topology_find_by_name() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), sample_packages());

    let logger = topology.find_by_name("@scope/logger");
    assert!(logger.is_some());
    let logger = logger.unwrap();
    assert_eq!(logger.name, "@scope/logger");
    assert_eq!(logger.path, PathBuf::from("libs/logger"));
    assert_eq!(logger.main_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn workspace_topology_find_by_name_missing() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), sample_packages());
    assert!(topology.find_by_name("@scope/nonexistent").is_none());
}

#[test]
fn workspace_topology_empty() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), vec![]);
    assert!(topology.is_empty());
    assert_eq!(topology.len(), 0);
    assert!(topology.find_by_name("anything").is_none());
}

#[test]
fn workspace_package_clone() {
    let pkg = WorkspacePackage {
        name: "@scope/logger".to_string(),
        path: PathBuf::from("libs/logger"),
        main_entry: Some("src/index.ts".to_string()),
        source_entry: None,
    };
    let cloned = pkg.clone();
    assert_eq!(cloned.name, pkg.name);
    assert_eq!(cloned.path, pkg.path);
    assert_eq!(cloned.main_entry, pkg.main_entry);
}

#[test]
fn workspace_topology_root() {
    let root = PathBuf::from("/my/workspace");
    let topology = WorkspaceTopology::new(root.clone(), vec![]);
    assert_eq!(topology.root(), root.as_path());
}

// Verify the trait is object-safe by using it as a trait object reference
#[test]
fn workspace_discovery_trait_is_object_safe() {
    use filescope_core::vfs::Vfs;
    struct MockDiscovery;
    impl WorkspaceDiscovery for MockDiscovery {
        fn discover(
            &self,
            _root: &std::path::Path,
            _vfs: &dyn Vfs,
        ) -> Result<WorkspaceTopology, filescope_core::error::DiagnosticBag> {
            Ok(WorkspaceTopology::new(PathBuf::from("/mock"), vec![]))
        }
    }

    let discovery: &dyn WorkspaceDiscovery = &MockDiscovery;
    let vfs = filescope_core::vfs::MemoryFs::new();
    let result = discovery.discover(std::path::Path::new("/test"), &vfs);
    assert!(result.is_ok());
    let topology = result.unwrap();
    assert!(topology.is_empty());
}
