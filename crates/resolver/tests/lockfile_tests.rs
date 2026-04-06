//! Tests for lockfile parsing and dependency index construction.
//!
//! Tests use real-world lockfile fixture snippets from crates/lockfile/tests/fixtures/.

use filescope_resolver::dependency_index::DependencyIndex;
use filescope_resolver::lockfile::npm::parse_npm_lockfile;
use filescope_resolver::lockfile::pnpm::parse_pnpm_lockfile;
use filescope_resolver::lockfile::yarn1::parse_yarn1_lockfile;
use filescope_resolver::lockfile::yarn_berry::parse_yarn_berry_lockfile;

mod npm_lockfile {
    use super::*;

    const V2_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/package-lock-v2.json");
    const V1_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/package-lock-v1.json");

    #[test]
    fn parses_v2_packages() {
        let index = parse_npm_lockfile(V2_FIXTURE).expect("should parse v2");
        assert!(!index.is_empty());
        // lodash, react, loose-envify, js-tokens = 4 packages (root and workspace link filtered)
        assert!(index.len() >= 4);
    }

    #[test]
    fn v2_lodash_version() {
        let index = parse_npm_lockfile(V2_FIXTURE).unwrap();
        let lodash = index.lookup("lodash").expect("lodash should be in index");
        assert_eq!(lodash.version, "4.17.21");
    }

    #[test]
    fn v2_react_present() {
        let index = parse_npm_lockfile(V2_FIXTURE).unwrap();
        assert!(index.lookup("react").is_some());
    }

    #[test]
    fn v2_workspace_link_excluded() {
        let index = parse_npm_lockfile(V2_FIXTURE).unwrap();
        // "my-workspace" is a link:true entry and should be filtered
        assert!(index.lookup("my-workspace").is_none());
    }

    #[test]
    fn parses_v1_packages() {
        let index = parse_npm_lockfile(V1_FIXTURE).expect("should parse v1");
        assert!(!index.is_empty());
    }

    #[test]
    fn v1_lodash_version() {
        let index = parse_npm_lockfile(V1_FIXTURE).unwrap();
        let lodash = index
            .lookup("lodash")
            .expect("lodash should be in v1 index");
        assert_eq!(lodash.version, "4.17.21");
    }

    #[test]
    fn invalid_json_returns_error() {
        let result = parse_npm_lockfile("not json");
        assert!(result.is_err());
    }
}

mod pnpm_lockfile {
    use super::*;

    const V9_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/pnpm-lock-v9.yaml");
    const V6_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/pnpm-lock-v6.yaml");

    #[test]
    fn parses_v9_packages() {
        let index = parse_pnpm_lockfile(V9_FIXTURE).expect("should parse v9");
        assert!(!index.is_empty());
    }

    #[test]
    fn v9_lodash_version() {
        let index = parse_pnpm_lockfile(V9_FIXTURE).unwrap();
        let lodash = index.lookup("lodash").expect("lodash should be in index");
        assert_eq!(lodash.version, "4.17.21");
    }

    #[test]
    fn v9_typescript_present() {
        let index = parse_pnpm_lockfile(V9_FIXTURE).unwrap();
        assert!(index.lookup("typescript").is_some());
    }

    #[test]
    fn parses_v6_packages() {
        let index = parse_pnpm_lockfile(V6_FIXTURE).expect("should parse v6");
        assert!(!index.is_empty());
    }

    #[test]
    fn invalid_yaml_returns_error() {
        let result = parse_pnpm_lockfile("not: [valid: yaml: {{{");
        assert!(result.is_err());
    }
}

mod yarn1_lockfile {
    use super::*;

    const FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/yarn-v1.lock");

    #[test]
    fn parses_yarn1_packages() {
        let index = parse_yarn1_lockfile(FIXTURE).expect("should parse yarn v1");
        assert!(!index.is_empty());
    }

    #[test]
    fn yarn1_lodash_version() {
        let index = parse_yarn1_lockfile(FIXTURE).unwrap();
        let lodash = index.lookup("lodash").expect("lodash should be in index");
        assert_eq!(lodash.version, "4.17.21");
    }

    #[test]
    fn yarn1_scoped_package_present() {
        let index = parse_yarn1_lockfile(FIXTURE).unwrap();
        assert!(index.lookup("@scope/pkg").is_some());
    }

    #[test]
    fn yarn1_react_present() {
        let index = parse_yarn1_lockfile(FIXTURE).unwrap();
        assert!(index.lookup("react").is_some());
    }
}

mod yarn_berry_lockfile {
    use super::*;

    const FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/yarn-berry.lock");

    #[test]
    fn parses_berry_packages() {
        let index = parse_yarn_berry_lockfile(FIXTURE).expect("should parse yarn berry");
        assert!(!index.is_empty());
    }

    #[test]
    fn berry_lodash_version() {
        let index = parse_yarn_berry_lockfile(FIXTURE).unwrap();
        let lodash = index.lookup("lodash").expect("lodash should be in index");
        assert_eq!(lodash.version, "4.17.21");
    }

    #[test]
    fn berry_scoped_package_present() {
        let index = parse_yarn_berry_lockfile(FIXTURE).unwrap();
        assert!(index.lookup("@scope/pkg").is_some());
    }

    #[test]
    fn berry_react_present() {
        let index = parse_yarn_berry_lockfile(FIXTURE).unwrap();
        assert!(index.lookup("react").is_some());
    }
}

mod lockfile_detection {
    use std::path::Path;

    use filescope_core::MemoryFs;
    use filescope_resolver::dependency_index::DependencyIndex;
    use filescope_resolver::lockfile::{load_dependency_index, lockfile_content_hash};

    const NPM_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/package-lock-v2.json");
    const PNPM_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/pnpm-lock-v9.yaml");
    const YARN1_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/yarn-v1.lock");
    const BERRY_FIXTURE: &str = include_str!("../../lockfile/tests/fixtures/yarn-berry.lock");

    #[test]
    fn no_lockfile_returns_none() {
        let vfs = MemoryFs::new();
        let result = load_dependency_index(Path::new("/project"), &vfs).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn detects_npm_lockfile() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/package-lock.json", NPM_FIXTURE);
        let index = load_dependency_index(Path::new("/project"), &vfs)
            .unwrap()
            .expect("should detect npm lockfile");
        assert!(index.lookup("lodash").is_some());
    }

    #[test]
    fn detects_pnpm_lockfile() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/pnpm-lock.yaml", PNPM_FIXTURE);
        let index = load_dependency_index(Path::new("/project"), &vfs)
            .unwrap()
            .expect("should detect pnpm lockfile");
        assert!(index.lookup("lodash").is_some());
    }

    #[test]
    fn detects_yarn1_lockfile() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/yarn.lock", YARN1_FIXTURE);
        let index = load_dependency_index(Path::new("/project"), &vfs)
            .unwrap()
            .expect("should detect yarn v1 lockfile");
        assert!(index.lookup("lodash").is_some());
    }

    #[test]
    fn detects_yarn_berry_lockfile() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/yarn.lock", BERRY_FIXTURE);
        let index = load_dependency_index(Path::new("/project"), &vfs)
            .unwrap()
            .expect("should detect yarn berry lockfile");
        assert!(index.lookup("lodash").is_some());
    }

    #[test]
    fn pnpm_takes_priority_over_npm() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/pnpm-lock.yaml", PNPM_FIXTURE);
        vfs.add_file("/project/package-lock.json", NPM_FIXTURE);
        let index = load_dependency_index(Path::new("/project"), &vfs)
            .unwrap()
            .expect("should detect pnpm lockfile");
        // pnpm fixture has typescript, npm fixture does not
        assert!(index.lookup("typescript").is_some());
    }

    #[test]
    fn content_hash_returns_none_when_no_lockfile() {
        let vfs = MemoryFs::new();
        assert!(lockfile_content_hash(Path::new("/project"), &vfs).is_none());
    }

    #[test]
    fn content_hash_returns_some_when_lockfile_exists() {
        let mut vfs = MemoryFs::new();
        vfs.add_file("/project/package-lock.json", NPM_FIXTURE);
        let hash = lockfile_content_hash(Path::new("/project"), &vfs);
        assert!(hash.is_some());
    }

    #[test]
    fn content_hash_changes_when_content_changes() {
        let mut vfs1 = MemoryFs::new();
        vfs1.add_file("/project/package-lock.json", NPM_FIXTURE);
        let hash1 = lockfile_content_hash(Path::new("/project"), &vfs1).unwrap();

        let mut vfs2 = MemoryFs::new();
        vfs2.add_file("/project/package-lock.json", "{}");
        let hash2 = lockfile_content_hash(Path::new("/project"), &vfs2).unwrap();

        assert_ne!(hash1, hash2);
    }
}
