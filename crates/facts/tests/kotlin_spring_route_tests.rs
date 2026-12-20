//! Tests for KotlinSpringRouteCollector.
//!
//! Verifies extraction of Spring route annotations from Kotlin source files:
//! @RestController, @Controller, @RequestMapping, @GetMapping, @PostMapping,
//! @PutMapping, @DeleteMapping, @PatchMapping.
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_facts::custom::kotlin_spring_route::SpringRoute;
use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext, FactCollector};

mod kotlin_spring_route {
    use super::*;

    fn make_collector() -> soll_facts::custom::kotlin_spring_route::KotlinSpringRouteCollector {
        soll_facts::custom::kotlin_spring_route::KotlinSpringRouteCollector::new()
    }

    fn parse_and_collect(source: &str) -> (soll_core::annotations::Annotations, DiagnosticBag) {
        let collector = make_collector();
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new(
            "src/main/kotlin/com/example/controller/UserController.kt".to_string(),
        );
        let file_id = FileId::from_root_relative(&path, &mut interner);

        // Parse with tree-sitter-kotlin
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_kotlin_ng::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(source, None).unwrap();

        // Parse imports for context
        let kotlin_parser = soll_parser::KotlinParser;
        let parsed = soll_parser::traits::LanguageParser::parse(
            &kotlin_parser,
            source,
            &path,
            file_id,
            &mut interner,
            &mut diagnostics,
        );

        let ctx = CollectorContext {
            ast: AstContext::Kotlin { tree: &tree },
            source,
            path: &path,
            file_id,
            imports: &parsed.imports,
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);
        (output.annotations, diagnostics)
    }

    // --- Trait compliance ---

    #[test]
    fn handles_kotlin_only() {
        let collector = make_collector();
        assert_eq!(collector.languages(), &[Language::Kotlin]);
    }

    #[test]
    fn requires_full_ast() {
        let collector = make_collector();
        assert_eq!(collector.ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn name_is_kotlin_spring_route() {
        let collector = make_collector();
        assert_eq!(collector.name(), "KotlinSpringRoute");
    }

    // --- Route extraction ---

    #[test]
    fn extracts_get_mapping() {
        let source = r#"
package com.example.controller

import org.springframework.web.bind.annotation.RestController
import org.springframework.web.bind.annotation.GetMapping

@RestController
class UserController {
    @GetMapping("/api/users")
    fun getUsers(): List<String> = listOf()
}
"#;
        let (annotations, _) = parse_and_collect(source);
        let routes: Option<Vec<SpringRoute>> =
            annotations.get(&soll_facts::custom::kotlin_spring_route::SPRING_ROUTE);
        assert!(routes.is_some(), "should have spring.route annotations");
        let routes = routes.unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].method, "GET");
        assert_eq!(routes[0].path, "/api/users");
    }

    #[test]
    fn extracts_multiple_mappings() {
        let source = r#"
package com.example.controller

import org.springframework.web.bind.annotation.*

@RestController
class UserController {
    @GetMapping("/api/users")
    fun getUsers(): List<String> = listOf()

    @PostMapping("/api/users")
    fun createUser(): String = ""

    @DeleteMapping("/api/users/{id}")
    fun deleteUser(): Unit {}
}
"#;
        let (annotations, _) = parse_and_collect(source);
        let routes: Option<Vec<SpringRoute>> =
            annotations.get(&soll_facts::custom::kotlin_spring_route::SPRING_ROUTE);
        let routes = routes.unwrap();
        assert_eq!(routes.len(), 3);
    }

    #[test]
    fn composes_class_and_method_paths() {
        let source = r#"
package com.example.controller

import org.springframework.web.bind.annotation.*

@RestController
@RequestMapping("/api/users")
class UserController {
    @GetMapping("/{id}")
    fun getUser(): String = ""

    @PostMapping
    fun createUser(): String = ""
}
"#;
        let (annotations, _) = parse_and_collect(source);
        let routes: Option<Vec<SpringRoute>> =
            annotations.get(&soll_facts::custom::kotlin_spring_route::SPRING_ROUTE);
        let routes = routes.unwrap();
        assert_eq!(routes.len(), 2);

        let paths: Vec<&str> = routes.iter().map(|r| r.path.as_str()).collect();
        assert!(paths.contains(&"/api/users/{id}"));
        assert!(paths.contains(&"/api/users"));
    }

    #[test]
    fn no_routes_in_non_controller_class() {
        let source = r#"
package com.example.service

class UserService {
    fun findAll(): List<String> = listOf()
}
"#;
        let (annotations, _) = parse_and_collect(source);
        let routes: Option<Vec<SpringRoute>> =
            annotations.get(&soll_facts::custom::kotlin_spring_route::SPRING_ROUTE);
        assert!(
            routes.is_none() || routes.unwrap().is_empty(),
            "non-controller class should have no routes"
        );
    }

    #[test]
    fn handles_put_and_patch_mappings() {
        let source = r#"
package com.example.controller

import org.springframework.web.bind.annotation.*

@RestController
class ItemController {
    @PutMapping("/api/items/{id}")
    fun updateItem(): String = ""

    @PatchMapping("/api/items/{id}")
    fun patchItem(): String = ""
}
"#;
        let (annotations, _) = parse_and_collect(source);
        let routes: Option<Vec<SpringRoute>> =
            annotations.get(&soll_facts::custom::kotlin_spring_route::SPRING_ROUTE);
        let routes = routes.unwrap();
        assert_eq!(routes.len(), 2);

        let methods: Vec<&str> = routes.iter().map(|r| r.method.as_str()).collect();
        assert!(methods.contains(&"PUT"));
        assert!(methods.contains(&"PATCH"));
    }

    #[test]
    fn returns_default_for_typescript_ast() {
        let collector = make_collector();
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/app.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let allocator = oxc_allocator::Allocator::default();
        let ret =
            oxc_parser::Parser::new(&allocator, "const x = 1;", oxc_span::SourceType::ts()).parse();

        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &ret.program,
                is_tsx: false,
            },
            source: "const x = 1;",
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);
        assert!(output.annotations.is_empty());
    }
}
