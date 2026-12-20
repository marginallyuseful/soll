use std::path::Path;
use std::sync::OnceLock;

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::ts_replay::{ReplayOutcome, TsReplay};

use crate::reducer::builtins::resolve_utils::{bare_package_name, is_relative_specifier};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

#[derive(Debug, Default)]
pub struct TsReplayReducer {
    replay: OnceLock<Option<TsReplay>>,
}

impl TsReplayReducer {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SpecifierReducer for TsReplayReducer {
    fn name(&self) -> &str {
        "TsReplay"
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
        let is_script = from_file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| {
                matches!(
                    e,
                    "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs"
                )
            });
        if !is_script || specifier.starts_with('#') {
            return SpecifierResolution::Skip;
        }
        let Some(replay) = self
            .replay
            .get_or_init(|| TsReplay::new(ctx.root, ctx.topology))
        else {
            return SpecifierResolution::Skip;
        };
        let relative = is_relative_specifier(specifier);
        match replay.resolve(from_file, specifier) {
            ReplayOutcome::NodeModules | ReplayOutcome::NotFound if relative => {
                SpecifierResolution::Skip
            }
            ReplayOutcome::Error(_) if relative => SpecifierResolution::Skip,
            ReplayOutcome::File(path) => {
                match RootRelativePath::from_absolute(&path, replay.root()) {
                    Some(rel) => SpecifierResolution::Resolved {
                        file_id: FileId::from_root_relative(&rel, ctx.interner),
                    },
                    None => SpecifierResolution::Unresolved,
                }
            }
            ReplayOutcome::Error(reason) => {
                let from = RootRelativePath::from_absolute(from_file, ctx.root).map_or_else(
                    || from_file.display().to_string(),
                    |p| p.as_str().to_owned(),
                );
                ctx.diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::MalformedPackageJson,
                        format!(
                            "TypeScript resolution of '{specifier}' from '{from}' failed: {reason}"
                        ),
                    )
                    .with_file(from),
                );
                SpecifierResolution::Unresolved
            }
            ReplayOutcome::NodeModules => SpecifierResolution::External {
                package_name: bare_package_name(specifier).to_string(),
            },
            ReplayOutcome::NotFound => {
                if ctx
                    .topology
                    .find_by_name(bare_package_name(specifier))
                    .is_some()
                {
                    SpecifierResolution::Unresolved
                } else {
                    SpecifierResolution::External {
                        package_name: bare_package_name(specifier).to_string(),
                    }
                }
            }
        }
    }
}
