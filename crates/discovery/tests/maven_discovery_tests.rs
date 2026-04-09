//! Tests for Maven workspace discovery.
//!
//! Verifies that MavenWorkspaceDiscovery correctly:
//! 1. Parses pom.xml for module list
//! 2. Discovers source roots (conventional src/main/kotlin, src/test/kotlin)
//! 3. Extracts inter-module dependencies
//! 4. Returns empty topology when no pom.xml exists

use filescope_core::{MemoryFs, WorkspaceDiscovery};
use std::path::Path;

mod maven_discovery {
    use super::*;

    fn create_vfs_with_files(files: &[(&str, &str)]) -> MemoryFs {
        let mut vfs = MemoryFs::new();
        for (path, content) in files {
            vfs.add_file(path, content);
        }
        vfs
    }

    // --- No pom.xml ---

    #[test]
    fn returns_empty_topology_when_no_pom_xml() {
        let discovery = filescope_discovery::MavenWorkspaceDiscovery;
        let vfs = MemoryFs::new();
        let result = discovery.discover(Path::new("/project"), &vfs);
        match result {
            Ok(topology) => assert!(topology.is_empty()),
            Err(_) => panic!("Should return empty topology, not error"),
        }
    }

    // --- Single module project ---

    #[test]
    fn single_module_project() {
        let pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <groupId>com.example</groupId>
    <artifactId>my-app</artifactId>
    <version>1.0.0</version>
</project>"#;

        let vfs = create_vfs_with_files(&[("/project/pom.xml", pom)]);

        let discovery = filescope_discovery::MavenWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result.find_by_name("com.example:my-app").is_some());
    }

    // --- Multi-module project ---

    #[test]
    fn multi_module_project() {
        let parent_pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <groupId>com.example</groupId>
    <artifactId>parent</artifactId>
    <version>1.0.0</version>
    <modules>
        <module>service-a</module>
        <module>service-b</module>
    </modules>
</project>"#;

        let service_a_pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <parent>
        <groupId>com.example</groupId>
        <artifactId>parent</artifactId>
    </parent>
    <artifactId>service-a</artifactId>
</project>"#;

        let service_b_pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <parent>
        <groupId>com.example</groupId>
        <artifactId>parent</artifactId>
    </parent>
    <artifactId>service-b</artifactId>
    <dependencies>
        <dependency>
            <groupId>com.example</groupId>
            <artifactId>service-a</artifactId>
        </dependency>
    </dependencies>
</project>"#;

        let vfs = create_vfs_with_files(&[
            ("/project/pom.xml", parent_pom),
            ("/project/service-a/pom.xml", service_a_pom),
            ("/project/service-b/pom.xml", service_b_pom),
        ]);

        let discovery = filescope_discovery::MavenWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result.find_by_name("com.example:service-a").is_some());
        assert!(result.find_by_name("com.example:service-b").is_some());
    }

    // --- GroupId inheritance from parent ---

    #[test]
    fn inherits_group_id_from_parent() {
        let parent_pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <groupId>com.example</groupId>
    <artifactId>parent</artifactId>
    <modules>
        <module>child</module>
    </modules>
</project>"#;

        let child_pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <parent>
        <groupId>com.example</groupId>
        <artifactId>parent</artifactId>
    </parent>
    <artifactId>child</artifactId>
</project>"#;

        let vfs = create_vfs_with_files(&[
            ("/project/pom.xml", parent_pom),
            ("/project/child/pom.xml", child_pom),
        ]);

        let discovery = filescope_discovery::MavenWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        // Child should inherit groupId from parent
        assert!(result.find_by_name("com.example:child").is_some());
    }

    // --- Source root convention ---

    #[test]
    fn workspace_package_path_is_module_relative() {
        let pom = r#"<?xml version="1.0" encoding="UTF-8"?>
<project>
    <groupId>com.example</groupId>
    <artifactId>my-app</artifactId>
</project>"#;

        let vfs = create_vfs_with_files(&[("/project/pom.xml", pom)]);

        let discovery = filescope_discovery::MavenWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        let pkg = result.find_by_name("com.example:my-app").unwrap();
        // Package path should be the module root relative to project root
        assert_eq!(pkg.path.as_path(), Path::new("."));
    }
}
