//! Tests for PHP namespace index and resolver.
//!
//! Verifies that:
//! 1. `PhpNamespaceIndex` builds a fqn → FileId map from `php.namespace` and
//!    `php.declarations` annotations.
//! 2. `PhpResolver` resolves namespace-qualified specifiers to source files.
//! 3. Unknown specifiers are returned as `External`.

use filescope_core::annotations::Annotations;
use filescope_core::category::{FileCategory, Language};
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::path::RootRelativePath;
use filescope_core::MemoryFs;
use filescope_facts::custom::php_exports::{PhpDeclaration, PhpDeclarationKind};
use filescope_facts::types::{ContentHash, FactsMap, FileFact};
use filescope_parser::types::ParsedFile;
use filescope_resolver::php::PhpResolver;
use filescope_resolver::php_index::PhpNamespaceIndex;
use filescope_resolver::{Resolve, ResolvedModule};
use std::path::Path;

/// Constructs a `FileFact` for a PHP file with optional namespace and declarations.
fn make_php_fact(
    interner: &mut Interner,
    path: &str,
    namespace: Option<&str>,
    declarations: Option<Vec<PhpDeclaration>>,
) -> FileFact {
    let rel = RootRelativePath::new(path.to_string());
    let file_id = FileId::from_root_relative(&rel, interner);
    let mut annotations = Annotations::new();
    if let Some(ns) = namespace {
        annotations.set("php.namespace", &ns.to_string());
    }
    if let Some(decls) = declarations {
        annotations.set("php.declarations", &decls);
    }

    FileFact {
        file_id,
        path: rel,
        category: FileCategory::Source(Language::Php),
        content_hash: ContentHash::from_bytes(path.as_bytes()),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: Annotations::new(),
        },
        annotations,
    }
}

mod php_namespace_index {
    use super::*;

    // --- Convention-based resolution ---

    #[test]
    fn convention_based_resolves_namespace_plus_stem() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(
            &mut interner,
            "src/Models/User.php",
            Some("App\\Models"),
            None,
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("App\\Models\\User"),
            Some(expected_id),
            "convention key namespace\\stem should resolve"
        );
    }

    #[test]
    fn convention_based_does_not_resolve_wrong_stem() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        facts.insert(make_php_fact(
            &mut interner,
            "src/Models/User.php",
            Some("App\\Models"),
            None,
        ));

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("App\\Models\\Order"),
            None,
            "non-existent stem should return None"
        );
    }

    // --- Declaration-based resolution ---

    #[test]
    fn declaration_based_resolves_function_by_name() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(
            &mut interner,
            "src/Helpers/DateHelper.php",
            Some("App\\Helpers"),
            Some(vec![PhpDeclaration::new(
                "format_date",
                PhpDeclarationKind::Function,
            )]),
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("App\\Helpers\\format_date"),
            Some(expected_id),
            "declaration key namespace\\name should resolve for functions"
        );
    }

    #[test]
    fn declaration_based_resolves_constant_by_name() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(
            &mut interner,
            "src/Config/Constants.php",
            Some("App\\Config"),
            Some(vec![PhpDeclaration::new(
                "MAX_RETRIES",
                PhpDeclarationKind::Constant,
            )]),
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("App\\Config\\MAX_RETRIES"),
            Some(expected_id),
            "declaration key should resolve for constants"
        );
    }

    // --- Global namespace (empty namespace) ---

    #[test]
    fn global_namespace_file_resolves_by_stem_alone() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(&mut interner, "helpers.php", Some(""), None);
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("helpers"),
            Some(expected_id),
            "empty namespace file resolves via stem-only key"
        );
    }

    #[test]
    fn global_namespace_declaration_resolves_by_name_alone() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(
            &mut interner,
            "src/global_functions.php",
            Some(""),
            Some(vec![PhpDeclaration::new(
                "array_flatten",
                PhpDeclarationKind::Function,
            )]),
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("array_flatten"),
            Some(expected_id),
            "global namespace declaration resolves by name alone"
        );
    }

    // --- Files without namespace annotation ---

    #[test]
    fn skips_files_without_namespace_annotation() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        facts.insert(make_php_fact(
            &mut interner,
            "src/NoNamespace.php",
            None,
            None,
        ));

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(
            index.resolve("NoNamespace"),
            None,
            "files without php.namespace annotation must not be indexed"
        );
        assert!(index.is_empty());
    }

    // --- Multiple files in same namespace ---

    #[test]
    fn multiple_files_in_same_namespace_are_both_indexed() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let user_fact = make_php_fact(
            &mut interner,
            "src/Models/User.php",
            Some("App\\Models"),
            None,
        );
        let order_fact = make_php_fact(
            &mut interner,
            "src/Models/Order.php",
            Some("App\\Models"),
            None,
        );
        let user_id = user_fact.file_id;
        let order_id = order_fact.file_id;
        facts.insert(user_fact);
        facts.insert(order_fact);

        let index = PhpNamespaceIndex::build(&facts);
        assert_eq!(index.resolve("App\\Models\\User"), Some(user_id));
        assert_eq!(index.resolve("App\\Models\\Order"), Some(order_id));
        assert_eq!(index.len(), 2);
    }

    // --- Empty index ---

    #[test]
    fn empty_facts_produces_empty_index() {
        let facts = FactsMap::new();
        let index = PhpNamespaceIndex::build(&facts);
        assert!(index.is_empty());
        assert_eq!(index.len(), 0);
        assert_eq!(index.resolve("Anything\\Whatever"), None);
    }

    // --- len / is_empty ---

    #[test]
    fn len_counts_unique_keys() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        // One convention key + one declaration key that differs from the convention
        facts.insert(make_php_fact(
            &mut interner,
            "src/Helpers/DateHelper.php",
            Some("App\\Helpers"),
            Some(vec![
                PhpDeclaration::new("format_date", PhpDeclarationKind::Function),
                PhpDeclaration::new("parse_date", PhpDeclarationKind::Function),
            ]),
        ));

        let index = PhpNamespaceIndex::build(&facts);
        // Convention key: App\Helpers\DateHelper
        // Declaration keys: App\Helpers\format_date, App\Helpers\parse_date
        assert_eq!(index.len(), 3);
        assert!(!index.is_empty());
    }
}

mod php_resolver {
    use super::*;

    fn make_vfs() -> MemoryFs {
        MemoryFs::new()
    }

    // --- Source resolution ---

    #[test]
    fn resolves_known_specifier_to_source() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_php_fact(
            &mut interner,
            "src/Models/User.php",
            Some("App\\Models"),
            None,
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = PhpNamespaceIndex::build(&facts);
        let resolver = PhpResolver::new(&index);
        let vfs = make_vfs();

        let result = resolver
            .resolve(
                "App\\Models\\User",
                Path::new("src/Controllers/UserController.php"),
                &mut interner,
                &vfs,
            )
            .expect("should not error");

        match result {
            ResolvedModule::Source { file_id, path } => {
                assert_eq!(file_id, expected_id);
                assert_eq!(path.to_str().unwrap(), "src/Models/User.php");
            }
            other => panic!("Expected Source, got {:?}", other),
        }
    }

    // --- External resolution ---

    #[test]
    fn unknown_specifier_returns_external() {
        let facts = FactsMap::new();
        let index = PhpNamespaceIndex::build(&facts);
        let resolver = PhpResolver::new(&index);
        let mut interner = Interner::new();
        let vfs = make_vfs();

        let result = resolver
            .resolve(
                "Symfony\\Component\\HttpKernel",
                Path::new("src/App.php"),
                &mut interner,
                &vfs,
            )
            .expect("should not error");

        match result {
            ResolvedModule::External { package_name } => {
                assert_eq!(package_name, "Symfony\\Component\\HttpKernel");
            }
            other => panic!("Expected External, got {:?}", other),
        }
    }

    #[test]
    fn empty_index_always_returns_external() {
        let facts = FactsMap::new();
        let index = PhpNamespaceIndex::build(&facts);
        let resolver = PhpResolver::new(&index);
        let mut interner = Interner::new();
        let vfs = make_vfs();

        let result = resolver
            .resolve(
                "App\\Models\\User",
                Path::new("src/App.php"),
                &mut interner,
                &vfs,
            )
            .expect("should not error");

        assert!(
            matches!(result, ResolvedModule::External { .. }),
            "empty index should return External for any specifier"
        );
    }

    // --- Does not emit Err for unresolved ---

    #[test]
    fn resolver_never_returns_err_for_unresolved() {
        let facts = FactsMap::new();
        let index = PhpNamespaceIndex::build(&facts);
        let resolver = PhpResolver::new(&index);
        let mut interner = Interner::new();
        let vfs = make_vfs();

        // Even completely nonsensical specifiers must not produce Err
        let result = resolver.resolve(
            "This\\Does\\Not\\Exist",
            Path::new("src/SomeFile.php"),
            &mut interner,
            &vfs,
        );
        assert!(
            result.is_ok(),
            "PhpResolver must not return Err for unknown specifiers"
        );
    }
}
