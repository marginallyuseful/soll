//! `PhpExportCollector` — extracts top-level PHP declarations.
//!
//! Walks the php-rs-parser AST for a PHP source file and records all top-level
//! class, interface, trait, enum, function, and constant definitions as a
//! `Vec<PhpDeclaration>` stored in `annotations["php.declarations"]`.
//!
//! The collector operates entirely from [`CollectorContext::source`] — the
//! raw PHP string — because the OXC `Program` in `CollectorContext::ast`
//! is irrelevant for PHP files (PHP is not valid JavaScript or TypeScript).
//! php-rs-parser is invoked internally within `collect`, so no PHP AST is
//! passed through the generic context.

use php_ast::ast::{NamespaceBody, StmtKind};
use serde::{Deserialize, Serialize};

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key for PHP declarations in a `FileFact`.
///
/// Consumers look up this key on `FileFact::annotations` to retrieve the
/// `Vec<PhpDeclaration>` for PHP files.
pub const PHP_DECLARATIONS: AnnotationKey<Vec<PhpDeclaration>> =
    AnnotationKey::new("php.declarations", TypeTag::VecPhpDeclaration);

/// The kind of a top-level PHP declaration.
///
/// Mirrors the six PHP definition statement kinds that are useful for
/// building coarse-grained dependency graphs: class-like types, callables,
/// and named constants.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PhpDeclarationKind {
    /// A `class Foo {}` declaration.
    Class,
    /// An `interface Foo {}` declaration.
    Interface,
    /// A `trait Foo {}` declaration.
    Trait,
    /// An `enum Foo {}` declaration.
    Enum,
    /// A `function foo() {}` declaration.
    Function,
    /// A `const FOO = ...` declaration.
    Constant,
}

/// A single named top-level PHP declaration.
///
/// Produced by [`PhpExportCollector`] for each class, interface, trait, enum,
/// function, or constant definition found at the top level of a PHP file
/// (including inside namespace blocks).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PhpDeclaration {
    /// The unqualified name of the symbol as it appears in source.
    ///
    /// For `class UserService {}` this is `"UserService"`. Namespace
    /// qualifiers are not included — only the identifier immediately after
    /// the keyword.
    pub name: String,
    /// The kind of this declaration.
    pub kind: PhpDeclarationKind,
}

impl soll_core::annotations::OrderedPayload for PhpDeclaration {}

impl PhpDeclaration {
    /// Creates a new `PhpDeclaration` with the given name and kind.
    pub fn new(name: &str, kind: PhpDeclarationKind) -> Self {
        Self {
            name: name.to_string(),
            kind,
        }
    }
}

/// Extracts top-level PHP class, interface, trait, enum, function, and
/// constant declarations from PHP source files.
///
/// This collector ignores the `AstContext` in `CollectorContext` — PHP is
/// not valid JavaScript, so the oxc parser is irrelevant. Instead, the
/// collector re-parses `CollectorContext::source` with php-rs-parser inside
/// `collect()`.
///
/// The `file_filter` restricts execution to `**/*.php` paths so the collector
/// is never invoked on TypeScript, JavaScript, or Rust files even if
/// `Language::Php` appears in `languages()`.
///
/// Results are stored as `annotations["php.declarations"]` on the
/// `CollectorOutput`. An empty file produces an empty `Vec`, not a missing
/// key.
#[derive(Debug)]
pub struct PhpExportCollector {
    /// Glob-based path filter that gates this collector to `*.php` files.
    filter: FileFilter,
}

impl PhpExportCollector {
    /// Creates a new `PhpExportCollector` with a default `**/*.php` filter.
    ///
    /// Use the returned instance directly or register it in a
    /// [`FactCollectorRegistry`](crate::custom::registry::FactCollectorRegistry)
    /// via `registry.add(PhpExportCollector::new())`.
    pub fn new() -> Self {
        Self {
            filter: FileFilter::Glob(vec!["**/*.php".to_string()]),
        }
    }
}

impl Default for PhpExportCollector {
    /// Returns a new `PhpExportCollector` with the default `**/*.php` filter.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for PhpExportCollector {
    fn name(&self) -> &str {
        "PhpExport"
    }

    fn languages(&self) -> &[Language] {
        &[Language::Php]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.filter)
    }

    /// Parses `ctx.source` with php-rs-parser and collects all top-level
    /// declarations into `annotations["php.declarations"]`.
    ///
    /// The `ctx.ast` field is intentionally unused — this collector re-parses
    /// the source as PHP. Any php-rs-parser errors are silently ignored so
    /// that partially-valid files still produce the declarations that were
    /// successfully parsed.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let arena = bumpalo::Bump::new();
        let result = php_rs_parser::parse(&arena, ctx.source);

        let mut declarations = Vec::new();
        for stmt in result.program.stmts.iter() {
            collect_stmt_kind(&stmt.kind, &mut declarations);
        }

        let mut output = CollectorOutput::default();
        output.annotations.set(&PHP_DECLARATIONS, &declarations);
        output
    }
}

/// Inspects a single statement kind and appends any discovered declaration to `out`.
///
/// Only top-level declaration kinds are handled. Control-flow statements,
/// expressions, and other non-declaration constructs are silently skipped.
/// `StmtKind::Namespace` is recursed into so the visitor reaches declarations
/// inside a namespace block.
fn collect_stmt_kind<'a, 's>(kind: &StmtKind<'a, 's>, out: &mut Vec<PhpDeclaration>) {
    match kind {
        StmtKind::Class(decl) => {
            if let Some(name) = decl.name {
                out.push(PhpDeclaration {
                    name: name.to_owned(),
                    kind: PhpDeclarationKind::Class,
                });
            }
        }
        StmtKind::Interface(decl) => {
            out.push(PhpDeclaration {
                name: decl.name.to_owned(),
                kind: PhpDeclarationKind::Interface,
            });
        }
        StmtKind::Trait(decl) => {
            out.push(PhpDeclaration {
                name: decl.name.to_owned(),
                kind: PhpDeclarationKind::Trait,
            });
        }
        StmtKind::Enum(decl) => {
            out.push(PhpDeclaration {
                name: decl.name.to_owned(),
                kind: PhpDeclarationKind::Enum,
            });
        }
        StmtKind::Function(decl) => {
            out.push(PhpDeclaration {
                name: decl.name.to_owned(),
                kind: PhpDeclarationKind::Function,
            });
        }
        StmtKind::Const(consts) => {
            for item in consts.iter() {
                out.push(PhpDeclaration {
                    name: item.name.to_owned(),
                    kind: PhpDeclarationKind::Constant,
                });
            }
        }
        StmtKind::Namespace(ns) => {
            if let NamespaceBody::Braced(stmts) = &ns.body {
                for stmt in stmts.iter() {
                    collect_stmt_kind(&stmt.kind, out);
                }
            }
        }
        _ => {}
    }
}
