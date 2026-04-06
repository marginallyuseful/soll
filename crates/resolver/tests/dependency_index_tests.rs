//! Tests for the DependencyIndex trait and LockfileDependencyIndex implementation.

use filescope_resolver::dependency_index::{
    DependencyIndex, ExternalDependency, LockfileDependencyIndex, EXTERNAL_DEP_KEY,
};

mod dependency_index {
    use super::*;

    #[test]
    fn new_index_is_empty() {
        let index = LockfileDependencyIndex::new();
        assert!(index.is_empty());
        assert_eq!(index.len(), 0);
    }

    #[test]
    fn insert_and_lookup_single_dep() {
        let mut index = LockfileDependencyIndex::new();
        index.insert(ExternalDependency {
            package_name: "lodash".to_string(),
            version: "4.17.21".to_string(),
        });

        assert!(!index.is_empty());
        assert_eq!(index.len(), 1);

        let dep = index.lookup("lodash").expect("should find lodash");
        assert_eq!(dep.package_name, "lodash");
        assert_eq!(dep.version, "4.17.21");
    }

    #[test]
    fn lookup_missing_returns_none() {
        let index = LockfileDependencyIndex::new();
        assert!(index.lookup("nonexistent").is_none());
    }

    #[test]
    fn insert_multiple_deps() {
        let mut index = LockfileDependencyIndex::new();
        index.insert(ExternalDependency {
            package_name: "react".to_string(),
            version: "18.2.0".to_string(),
        });
        index.insert(ExternalDependency {
            package_name: "@types/react".to_string(),
            version: "18.2.0".to_string(),
        });
        index.insert(ExternalDependency {
            package_name: "typescript".to_string(),
            version: "5.3.3".to_string(),
        });

        assert_eq!(index.len(), 3);
        assert!(index.lookup("react").is_some());
        assert!(index.lookup("@types/react").is_some());
        assert!(index.lookup("typescript").is_some());
        assert!(index.lookup("vue").is_none());
    }

    #[test]
    fn insert_overwrites_existing_version() {
        let mut index = LockfileDependencyIndex::new();
        index.insert(ExternalDependency {
            package_name: "lodash".to_string(),
            version: "4.17.20".to_string(),
        });
        index.insert(ExternalDependency {
            package_name: "lodash".to_string(),
            version: "4.17.21".to_string(),
        });

        assert_eq!(index.len(), 1);
        let dep = index.lookup("lodash").unwrap();
        assert_eq!(dep.version, "4.17.21");
    }

    #[test]
    fn external_dep_key_constant() {
        assert_eq!(EXTERNAL_DEP_KEY, "external-dep");
    }

    #[test]
    fn external_dependency_serialization_roundtrip() {
        let dep = ExternalDependency {
            package_name: "react".to_string(),
            version: "18.2.0".to_string(),
        };
        let bytes = postcard::to_allocvec(&dep).expect("serialize");
        let restored: ExternalDependency = postcard::from_bytes(&bytes).expect("deserialize");
        assert_eq!(restored.package_name, "react");
        assert_eq!(restored.version, "18.2.0");
    }

    #[test]
    fn trait_object_usage() {
        let mut index = LockfileDependencyIndex::new();
        index.insert(ExternalDependency {
            package_name: "serde".to_string(),
            version: "1.0.0".to_string(),
        });

        // Verify it can be used as a trait object
        let dyn_index: &dyn DependencyIndex = &index;
        assert_eq!(dyn_index.len(), 1);
        assert!(!dyn_index.is_empty());
        assert!(dyn_index.lookup("serde").is_some());
    }
}
