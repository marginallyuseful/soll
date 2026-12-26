use std::path::Path;
use std::sync::{Arc, OnceLock};

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::path::normalize_path;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_core::Vfs;
use soll_resolver::ts_replay::{ReplayErrorKind, ReplayOutcome, RepoSnapshot, TsReplay};
use soll_resolver::types::PackageJson;

use crate::reducer::builtins::resolve_utils::{
    bare_package_name, is_relative_specifier, is_script_file,
};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves an import as TypeScript does, through the replay in soll-resolver.
#[derive(Debug, Default)]
pub struct TsReplayReducer {
    replay: OnceLock<Option<TsReplay>>,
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
            ReplayOutcome::NodeModules | ReplayOutcome::NotFound if relative => {
                SpecifierResolution::Skip
            }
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
        package_file(specifier, ctx).into_iter().collect()
    }
}

fn package_file(specifier: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
    let files = ctx.file_set?;
    let name = bare_package_name(specifier);
    let package = ctx.topology.find_by_name(name)?;
    let directory = RootRelativePath::from_absolute(&package.path, ctx.root)?;
    let subpath = specifier[name.len()..].trim_start_matches('/');
    let key = if subpath.is_empty() {
        ".".to_string()
    } else {
        format!("./{subpath}")
    };
    let manifest = PackageJson::from_path(&package.path.join("package.json"), ctx.vfs).ok()?;
    let mut targets = vec![manifest.resolve_export(&key)];
    if subpath.is_empty() {
        targets.push(manifest.main);
    } else {
        targets.push(Some(subpath.to_string()));
    }
    let found = targets.into_iter().flatten().find_map(|target| {
        let joined = Path::new(directory.as_str()).join(target.trim_start_matches("./"));
        let path = normalize_path(&joined).to_string_lossy().into_owned();
        files.contains(&path).then_some(path)
    })?;
    Some(FileId::new(ctx.interner.intern(&found)))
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
