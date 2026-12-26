use std::path::Path;
use std::sync::{Arc, OnceLock};

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_core::Vfs;
use soll_resolver::ts_replay::{ReplayErrorKind, ReplayOutcome, RepoSnapshot, TsReplay};

use crate::reducer::builtins::build_output::BuildOutputSources;
use crate::reducer::builtins::resolve_utils::{
    bare_package_name, is_relative_specifier, is_script_file,
};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves an import as TypeScript does, through the replay in soll-resolver.
#[derive(Debug, Default)]
pub struct TsReplayReducer {
    replay: OnceLock<Option<TsReplay>>,
    build_output: BuildOutputSources,
}

impl TsReplayReducer {
    pub fn new() -> Self {
        Self::default()
    }
}

fn walk_vfs(vfs: &dyn Vfs, root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(children) = vfs.read_dir(dir) else {
        return;
    };
    for child in children {
        let name = child
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name == "node_modules" || name == ".git" {
            continue;
        }
        if vfs.is_dir(&child) {
            walk_vfs(vfs, root, &child, out);
        } else if let Ok(relative) = child.strip_prefix(root) {
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn error_code(kind: ReplayErrorKind) -> ErrorCode {
    match kind {
        ReplayErrorKind::Manifest => ErrorCode::MalformedPackageJson,
        ReplayErrorKind::Config => ErrorCode::MalformedTsconfig,
        ReplayErrorKind::Io => ErrorCode::IoError,
        ReplayErrorKind::Unresolvable => ErrorCode::UnresolvedImport,
    }
}

fn replay_diagnostic(
    kind: ReplayErrorKind,
    reason: &str,
    specifier: &str,
    from_file: &Path,
    root: &Path,
) -> Diagnostic {
    let from = RootRelativePath::from_absolute(from_file, root).map_or_else(
        || from_file.display().to_string(),
        |p| p.as_str().to_owned(),
    );
    Diagnostic::new(
        error_code(kind),
        format!("TypeScript resolution of '{specifier}' from '{from}' failed: {reason}"),
    )
    .with_file(from)
}

pub(super) fn build_snapshot(root: &Path, ctx: &ReducerContext<'_>) -> Arc<RepoSnapshot> {
    let read = |path: &Path| ctx.vfs.read_to_string(path);
    Arc::new(match ctx.file_set {
        Some(set) => RepoSnapshot::new(root, set.iter().map(String::as_str), read),
        None => {
            let mut files = Vec::new();
            walk_vfs(ctx.vfs, root, root, &mut files);
            RepoSnapshot::new(root, files.iter().map(String::as_str), read)
        }
    })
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
        if !is_script_file(from_file) || specifier.starts_with('#') {
            return SpecifierResolution::Skip;
        }
        let Some(replay) = self.replay.get_or_init(|| {
            let root = ctx
                .root
                .canonicalize()
                .unwrap_or_else(|_| ctx.root.to_path_buf());
            TsReplay::new(&root, ctx.topology, build_snapshot(&root, ctx))
        }) else {
            return SpecifierResolution::Skip;
        };
        let relative = is_relative_specifier(specifier);
        match replay.resolve(from_file, specifier) {
            ReplayOutcome::NotFound if relative => {
                match self
                    .build_output
                    .source_of_relative(specifier, from_file, ctx)
                {
                    Some(file_id) => SpecifierResolution::Resolved { file_id },
                    None => SpecifierResolution::Skip,
                }
            }
            ReplayOutcome::NodeModules if relative => SpecifierResolution::Skip,
            ReplayOutcome::File(path) => {
                match RootRelativePath::from_absolute(&path, replay.root()) {
                    Some(rel) => SpecifierResolution::Resolved {
                        file_id: FileId::from_root_relative(&rel, ctx.interner),
                    },
                    None => SpecifierResolution::Unresolved,
                }
            }
            ReplayOutcome::Error { kind, reason } => {
                ctx.diagnostics.push(replay_diagnostic(
                    kind, &reason, specifier, from_file, ctx.root,
                ));
                if relative {
                    SpecifierResolution::Skip
                } else {
                    SpecifierResolution::Unresolved
                }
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

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let names_workspace_package = !is_relative_specifier(specifier)
            && ctx
                .topology
                .find_by_name(bare_package_name(specifier))
                .is_some();
        let unresolved = names_workspace_package
            && self
                .replay
                .get()
                .and_then(Option::as_ref)
                .is_some_and(|replay| {
                    matches!(
                        replay.resolve(from_file, specifier),
                        ReplayOutcome::NotFound
                    )
                });
        if !unresolved {
            return Vec::new();
        }
        self.build_output
            .source_of_workspace_import(specifier, ctx)
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_error_kind_has_its_own_error_code() {
        assert_eq!(
            error_code(ReplayErrorKind::Manifest),
            ErrorCode::MalformedPackageJson
        );
        assert_eq!(
            error_code(ReplayErrorKind::Config),
            ErrorCode::MalformedTsconfig
        );
        assert_eq!(error_code(ReplayErrorKind::Io), ErrorCode::IoError);
        assert_eq!(
            error_code(ReplayErrorKind::Unresolvable),
            ErrorCode::UnresolvedImport
        );
    }
}
