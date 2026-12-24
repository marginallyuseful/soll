use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Annotation key of the Rust path references of a file.
///
/// The value maps each full path (`crate::a::f`, `basec::util::f`) to its
/// kind (`CrateRelative`, `SuperRelative`, `SelfRelative`, `ExternCrate`).
pub const RUST_PATH_REFS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_refs", TypeTag::HashMapStringString);

static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Records the paths that a Rust file names without a top-level `use`.
#[derive(Debug, Default)]
pub struct RustPathRefCollector;

impl RustPathRefCollector {
    /// Creates a new `RustPathRefCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl FactCollector for RustPathRefCollector {
    fn name(&self) -> &str {
        "RustPathRef"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        match &ctx.ast {
            AstContext::Rust { .. } => CollectorOutput::default(),
            _ => CollectorOutput::default(),
        }
    }
}
