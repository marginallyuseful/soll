use std::path::Path;
use std::sync::OnceLock;

use soll_core::FileId;
use soll_resolver::compiled_output::{is_compiled_script, is_tsconfig_name, CompiledOutputMap};
use soll_resolver::typescript::strip_vite_query;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

pub fn output_map<'a>(
    ctx: &ReducerContext<'_>,
    paths: impl Iterator<Item = &'a str>,
) -> CompiledOutputMap {
    CompiledOutputMap::build(paths.filter(|path| is_tsconfig_name(path)), |path| {
        ctx.vfs.read_to_string(&ctx.root.join(path)).ok()
    })
}

#[derive(Debug, Default)]
pub struct CompiledOutputReducer {
    map: OnceLock<CompiledOutputMap>,
}

impl CompiledOutputReducer {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SpecifierReducer for CompiledOutputReducer {
    fn name(&self) -> &str {
        "CompiledOutput"
    }

    fn cache_scope(&self) -> CacheScope {
        CacheScope::Global
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let specifier = strip_vite_query(specifier);
        if !is_relative_specifier(specifier) || !is_compiled_script(specifier) {
            return SpecifierResolution::Skip;
        }
        let Some(set) = ctx.file_set else {
            return SpecifierResolution::Skip;
        };
        let Some(compiled) = resolve_relative_base(specifier, from_file) else {
            return SpecifierResolution::Skip;
        };
        let map = self
            .map
            .get_or_init(|| output_map(ctx, set.iter().map(String::as_str)));
        match map
            .sources_of(&compiled)
            .into_iter()
            .find(|source| set.contains(source))
        {
            Some(source) => SpecifierResolution::Resolved {
                file_id: FileId::new(ctx.interner.intern(&source)),
            },
            None => SpecifierResolution::Skip,
        }
    }
}
