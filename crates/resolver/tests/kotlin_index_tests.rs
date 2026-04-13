//! Tests for the Kotlin declaration index.
//!
//! Verifies that KotlinDeclarationIndex correctly:
//! 1. Builds a (package, name) → FileId index from FactsMap annotations
//! 2. Resolves declarations by package and name
//! 3. Respects internal visibility scoping per module
//! 4. Handles multiple declarations per file

use soll_core::annotations::Annotations;
use soll_core::category::FileCategory;
use soll_core::ids::FileId;
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_parser::types::ParsedFile;
use soll_resolver::kotlin_index::{KotlinDeclaration, KotlinDeclarationIndex, Visibility};
use std::path::PathBuf;

mod kotlin_declaration_index {
    use super::*;

    /// Creates a FileFact with Kotlin declarations annotations.
    fn make_kotlin_fact(
        interner: &mut Interner,
        path: &str,
        package: &str,
        declarations: Vec<KotlinDeclaration>,
    ) -> FileFact {
        let rel = RootRelativePath::new(path.to_string());
        let file_id = FileId::from_root_relative(&rel, interner);
        let mut annotations = Annotations::new();
        annotations.set("kotlin.package", &package.to_string());
        annotations.set("kotlin.declarations", &declarations);

        FileFact {
            file_id,
            path: rel,
            category: FileCategory::Source(soll_core::category::Language::Kotlin),
            content_hash: ContentHash::from_bytes(path.as_bytes()),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                dynamic_imports: vec![],
                annotations: Annotations::new(),
                virtual_nodes: vec![],
            },
            annotations,
        }
    }

    fn empty_topology() -> WorkspaceTopology {
        WorkspaceTopology::empty()
    }

    // --- Basic resolution ---

    #[test]
    fn resolves_single_declaration() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_kotlin_fact(
            &mut interner,
            "src/main/kotlin/com/example/UserService.kt",
            "com.example",
            vec![KotlinDeclaration::new("UserService", Visibility::Public)],
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(
            index.resolve("com.example", "UserService", None),
            Some(expected_id)
        );
    }

    #[test]
    fn returns_none_for_unknown_declaration() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        facts.insert(make_kotlin_fact(
            &mut interner,
            "src/main/kotlin/com/example/UserService.kt",
            "com.example",
            vec![KotlinDeclaration::new("UserService", Visibility::Public)],
        ));

        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(index.resolve("com.example", "OrderService", None), None);
    }

    #[test]
    fn returns_none_for_unknown_package() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        facts.insert(make_kotlin_fact(
            &mut interner,
            "src/main/kotlin/com/example/UserService.kt",
            "com.example",
            vec![KotlinDeclaration::new("UserService", Visibility::Public)],
        ));

        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(index.resolve("com.other", "UserService", None), None);
    }

    // --- Multiple declarations per file ---

    #[test]
    fn resolves_multiple_declarations_in_same_file() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_kotlin_fact(
            &mut interner,
            "src/main/kotlin/com/example/Models.kt",
            "com.example",
            vec![
                KotlinDeclaration::new("User", Visibility::Public),
                KotlinDeclaration::new("Order", Visibility::Public),
                KotlinDeclaration::new("Product", Visibility::Public),
            ],
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(
            index.resolve("com.example", "User", None),
            Some(expected_id)
        );
        assert_eq!(
            index.resolve("com.example", "Order", None),
            Some(expected_id)
        );
        assert_eq!(
            index.resolve("com.example", "Product", None),
            Some(expected_id)
        );
    }

    // --- Internal visibility ---

    #[test]
    fn internal_declaration_visible_from_same_module() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_kotlin_fact(
            &mut interner,
            "service-a/src/main/kotlin/com/example/InternalHelper.kt",
            "com.example",
            vec![KotlinDeclaration::new(
                "InternalHelper",
                Visibility::Internal,
            )],
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let topology = WorkspaceTopology::new(
            PathBuf::from("/project"),
            vec![WorkspacePackage {
                name: "service-a".to_string(),
                path: PathBuf::from("service-a"),
                main_entry: None,
                source_entry: None,
            }],
        );

        let index = KotlinDeclarationIndex::build(&facts, &topology);
        assert_eq!(
            index.resolve("com.example", "InternalHelper", Some("service-a")),
            Some(expected_id)
        );
    }

    #[test]
    fn internal_declaration_not_visible_from_different_module() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        facts.insert(make_kotlin_fact(
            &mut interner,
            "service-a/src/main/kotlin/com/example/InternalHelper.kt",
            "com.example",
            vec![KotlinDeclaration::new(
                "InternalHelper",
                Visibility::Internal,
            )],
        ));

        let topology = WorkspaceTopology::new(
            PathBuf::from("/project"),
            vec![
                WorkspacePackage {
                    name: "service-a".to_string(),
                    path: PathBuf::from("service-a"),
                    main_entry: None,
                    source_entry: None,
                },
                WorkspacePackage {
                    name: "service-b".to_string(),
                    path: PathBuf::from("service-b"),
                    main_entry: None,
                    source_entry: None,
                },
            ],
        );

        let index = KotlinDeclarationIndex::build(&facts, &topology);
        // service-b cannot see service-a's internal declaration
        assert_eq!(
            index.resolve("com.example", "InternalHelper", Some("service-b")),
            None
        );
    }

    #[test]
    fn internal_declaration_visible_when_no_module_context() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        let fact = make_kotlin_fact(
            &mut interner,
            "service-a/src/main/kotlin/com/example/InternalHelper.kt",
            "com.example",
            vec![KotlinDeclaration::new(
                "InternalHelper",
                Visibility::Internal,
            )],
        );
        let expected_id = fact.file_id;
        facts.insert(fact);

        let topology = WorkspaceTopology::new(
            PathBuf::from("/project"),
            vec![WorkspacePackage {
                name: "service-a".to_string(),
                path: PathBuf::from("service-a"),
                main_entry: None,
                source_entry: None,
            }],
        );

        let index = KotlinDeclarationIndex::build(&facts, &topology);
        // Without module context, internal is visible (no enforcement possible)
        assert_eq!(
            index.resolve("com.example", "InternalHelper", None),
            Some(expected_id)
        );
    }

    // --- Empty facts ---

    #[test]
    fn empty_facts_produces_empty_index() {
        let facts = FactsMap::new();
        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(index.resolve("com.example", "Anything", None), None);
        assert_eq!(index.len(), 0);
    }

    // --- Files without declarations annotation ---

    #[test]
    fn skips_files_without_declarations_annotation() {
        let mut interner = Interner::new();
        let mut facts = FactsMap::new();

        // File with package but no declarations annotation
        let rel = RootRelativePath::new("src/main/kotlin/com/example/NoDecls.kt".to_string());
        let file_id = FileId::from_root_relative(&rel, &mut interner);
        let mut annotations = Annotations::new();
        annotations.set("kotlin.package", &"com.example".to_string());

        facts.insert(FileFact {
            file_id,
            path: rel,
            category: FileCategory::Source(soll_core::category::Language::Kotlin),
            content_hash: ContentHash::from_bytes(b"no-decls"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                dynamic_imports: vec![],
                annotations: Annotations::new(),
                virtual_nodes: vec![],
            },
            annotations,
        });

        let index = KotlinDeclarationIndex::build(&facts, &empty_topology());
        assert_eq!(index.len(), 0);
    }
}
