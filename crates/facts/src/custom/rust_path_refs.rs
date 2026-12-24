use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

pub const RUST_PATH_REFS: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.path_refs", TypeTag::HashMapStringString);

static RUST_LANGUAGES: &[Language] = &[Language::Rust];

#[derive(Debug, Default)]
pub struct RustPathRefCollector;

impl RustPathRefCollector {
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
