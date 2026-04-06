//! Tests for the shared file-relative resolution utility.

mod resolve_utils {
    use filescope_graph::reducer::builtins::resolve_utils::{
        is_relative_specifier, resolve_relative_base,
    };
    use std::path::Path;

    // ── is_relative_specifier ───────────────────────────────────────────

    #[test]
    fn dot_slash_is_relative() {
        assert!(is_relative_specifier("./foo"));
    }

    #[test]
    fn dot_dot_slash_is_relative() {
        assert!(is_relative_specifier("../foo"));
    }

    #[test]
    fn bare_dot_is_relative() {
        assert!(is_relative_specifier("."));
    }

    #[test]
    fn bare_dot_dot_is_relative() {
        assert!(is_relative_specifier(".."));
    }

    #[test]
    fn bare_specifier_is_not_relative() {
        assert!(!is_relative_specifier("react"));
    }

    #[test]
    fn scoped_package_is_not_relative() {
        assert!(!is_relative_specifier("@scope/pkg"));
    }

    #[test]
    fn absolute_path_is_not_relative() {
        assert!(!is_relative_specifier("/absolute/path"));
    }

    #[test]
    fn dotfile_is_not_relative() {
        // ".eslintrc" starts with "." but is not "./..." or ".."
        assert!(!is_relative_specifier(".eslintrc"));
    }

    // ── resolve_relative_base ───────────────────────────────────────────

    #[test]
    fn simple_sibling_import() {
        // from src/bar.ts, import ./foo => src/foo
        let result = resolve_relative_base("./foo", Path::new("src/bar.ts"));
        assert_eq!(result, Some("src/foo".to_string()));
    }

    #[test]
    fn sibling_with_extension() {
        // from src/bar.ts, import ./foo.ts => src/foo.ts
        let result = resolve_relative_base("./foo.ts", Path::new("src/bar.ts"));
        assert_eq!(result, Some("src/foo.ts".to_string()));
    }

    #[test]
    fn parent_traversal() {
        // from src/deep/bar.ts, import ../foo => src/foo
        let result = resolve_relative_base("../foo", Path::new("src/deep/bar.ts"));
        assert_eq!(result, Some("src/foo".to_string()));
    }

    #[test]
    fn double_parent_traversal() {
        // from src/a/b/bar.ts, import ../../foo => src/foo
        let result = resolve_relative_base("../../foo", Path::new("src/a/b/bar.ts"));
        assert_eq!(result, Some("src/foo".to_string()));
    }

    #[test]
    fn nested_directory() {
        // from src/bar.ts, import ./utils/helper => src/utils/helper
        let result = resolve_relative_base("./utils/helper", Path::new("src/bar.ts"));
        assert_eq!(result, Some("src/utils/helper".to_string()));
    }

    #[test]
    fn from_root_file() {
        // from index.ts, import ./src/foo => src/foo
        let result = resolve_relative_base("./src/foo", Path::new("index.ts"));
        assert_eq!(result, Some("src/foo".to_string()));
    }

    #[test]
    fn bare_specifier_returns_none() {
        let result = resolve_relative_base("react", Path::new("src/bar.ts"));
        assert_eq!(result, None);
    }

    #[test]
    fn scoped_package_returns_none() {
        let result = resolve_relative_base("@scope/pkg", Path::new("src/bar.ts"));
        assert_eq!(result, None);
    }

    #[test]
    fn bare_dot_resolves_to_parent_dir() {
        // from src/index.ts, import . => src
        let result = resolve_relative_base(".", Path::new("src/index.ts"));
        assert_eq!(result, Some("src".to_string()));
    }

    #[test]
    fn bare_dot_dot_resolves_to_grandparent() {
        // from src/deep/index.ts, import .. => src
        let result = resolve_relative_base("..", Path::new("src/deep/index.ts"));
        assert_eq!(result, Some("src".to_string()));
    }

    #[test]
    fn parent_traversal_from_deep_path() {
        // from packages/core/src/utils/helper.ts, import ../../lib/types => packages/core/lib/types
        let result = resolve_relative_base(
            "../../lib/types",
            Path::new("packages/core/src/utils/helper.ts"),
        );
        assert_eq!(result, Some("packages/core/lib/types".to_string()));
    }
}
