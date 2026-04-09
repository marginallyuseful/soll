//! Tests for Gradle workspace discovery.
//!
//! Verifies that GradleWorkspaceDiscovery correctly:
//! 1. Parses settings.gradle(.kts) for module list
//! 2. Maps Gradle module paths to workspace packages
//! 3. Returns empty topology when no Gradle files exist
//! 4. Handles both Kotlin DSL and Groovy DSL

use filescope_core::{MemoryFs, WorkspaceDiscovery};
use std::path::Path;

mod gradle_discovery {
    use super::*;

    fn create_vfs_with_files(files: &[(&str, &str)]) -> MemoryFs {
        let mut vfs = MemoryFs::new();
        for (path, content) in files {
            vfs.add_file(path, content);
        }
        vfs
    }

    // --- No Gradle files ---

    #[test]
    fn returns_empty_topology_when_no_gradle_files() {
        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let vfs = MemoryFs::new();
        let result = discovery.discover(Path::new("/project"), &vfs);
        match result {
            Ok(topology) => assert!(topology.is_empty()),
            Err(_) => panic!("Should return empty topology, not error"),
        }
    }

    // --- Single module project ---

    #[test]
    fn single_module_project_with_settings_kts() {
        let settings = r#"rootProject.name = "my-app""#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", settings),
            ("/project/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result.find_by_name("my-app").is_some());
        let pkg = result.find_by_name("my-app").unwrap();
        assert_eq!(pkg.path, std::path::PathBuf::from("."));
    }

    // --- Multi-module project (Kotlin DSL) ---

    #[test]
    fn multi_module_kts_with_includes() {
        let settings = r#"
rootProject.name = "parent"
include(":service-a")
include(":service-b")
"#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", settings),
            ("/project/service-a/build.gradle.kts", ""),
            ("/project/service-b/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result.find_by_name(":service-a").is_some());
        assert!(result.find_by_name(":service-b").is_some());
    }

    // --- Multi-argument include (Kotlin DSL) ---

    #[test]
    fn multi_argument_include_kts() {
        let settings = r#"
rootProject.name = "parent"
include(":module-a", ":module-b", ":module-c")
"#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", settings),
            ("/project/module-a/build.gradle.kts", ""),
            ("/project/module-b/build.gradle.kts", ""),
            ("/project/module-c/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 3);
        assert!(result.find_by_name(":module-a").is_some());
        assert!(result.find_by_name(":module-b").is_some());
        assert!(result.find_by_name(":module-c").is_some());
    }

    // --- Groovy DSL ---

    #[test]
    fn groovy_dsl_with_single_quotes() {
        let settings = "
rootProject.name = 'my-app'
include ':service-a'
include ':service-b'
";
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle", settings),
            ("/project/service-a/build.gradle", ""),
            ("/project/service-b/build.gradle", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result.find_by_name(":service-a").is_some());
        assert!(result.find_by_name(":service-b").is_some());
    }

    // --- Groovy multi-arg include ---

    #[test]
    fn groovy_multi_argument_include() {
        let settings = "
rootProject.name = 'parent'
include ':service-a', ':service-b'
";
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle", settings),
            ("/project/service-a/build.gradle", ""),
            ("/project/service-b/build.gradle", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result.find_by_name(":service-a").is_some());
        assert!(result.find_by_name(":service-b").is_some());
    }

    // --- Module path mapping ---

    #[test]
    fn module_path_maps_colon_to_directory_separator() {
        let settings = r#"
rootProject.name = "parent"
include(":libs:core")
"#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", settings),
            ("/project/libs/core/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 1);
        let pkg = result.find_by_name(":libs:core").unwrap();
        assert_eq!(pkg.path, std::path::PathBuf::from("libs/core"));
    }

    // --- Prefers settings.gradle.kts over settings.gradle ---

    #[test]
    fn prefers_kts_over_groovy_when_both_exist() {
        let kts_settings = r#"rootProject.name = "kts-project"
include(":mod-a")
"#;
        let groovy_settings = "rootProject.name = 'groovy-project'
include ':mod-b'
";
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", kts_settings),
            ("/project/settings.gradle", groovy_settings),
            ("/project/mod-a/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result.find_by_name(":mod-a").is_some());
    }

    // --- Groovy double-quote strings ---

    #[test]
    fn groovy_dsl_with_double_quotes() {
        let settings = r#"
rootProject.name = "my-app"
include ":service-a"
include ":service-b"
"#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle", settings),
            ("/project/service-a/build.gradle", ""),
            ("/project/service-b/build.gradle", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result.find_by_name(":service-a").is_some());
        assert!(result.find_by_name(":service-b").is_some());
    }

    // --- Includes without leading colon ---

    #[test]
    fn includes_without_leading_colon() {
        let settings = r#"
rootProject.name = "parent"
include("service-a")
"#;
        let vfs = create_vfs_with_files(&[
            ("/project/settings.gradle.kts", settings),
            ("/project/service-a/build.gradle.kts", ""),
        ]);

        let discovery = filescope_discovery::GradleWorkspaceDiscovery;
        let result = discovery.discover(Path::new("/project"), &vfs).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result.find_by_name("service-a").is_some());
        let pkg = result.find_by_name("service-a").unwrap();
        assert_eq!(pkg.path, std::path::PathBuf::from("service-a"));
    }
}
