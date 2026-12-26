use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use soll_core::path::normalize_path;
use soll_core::FileId;

use super::extension_probe::ExtensionProbeReducer;
use super::resolve_utils::resolve_relative_base;
use super::ts_replay::SharedReplay;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

#[derive(Debug, Default)]
pub struct RootDirsReducer {
    replay: Arc<SharedReplay>,
}

impl RootDirsReducer {
    pub fn sharing(replay: Arc<SharedReplay>) -> Self {
        Self { replay }
    }
}

fn taken_next_to_importer(
    specifier: &str,
    resolved: &str,
    from_file: &Path,
    set: &FxHashSet<String>,
    ctx: &mut ReducerContext<'_>,
) -> bool {
    candidates(resolved)
        .iter()
        .any(|path| set.contains(path) || ctx.vfs.is_file(&ctx.root.join(path)))
        || matches!(
            ExtensionProbeReducer::new().resolve_specifier(specifier, from_file, ctx),
            SpecifierResolution::Resolved { .. }
        )
}

fn is_next_to_importer(target: &str, resolved: &str) -> bool {
    let stem = SCRIPT_EXTENSIONS
        .iter()
        .find_map(|ext| resolved.strip_suffix(ext))
        .unwrap_or(resolved);
    target == resolved
        || target
            .strip_prefix(stem)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('/'))
}

const SCRIPT_EXTENSIONS: [&str; 8] = [".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts"];

pub(crate) fn root_target_of_dot_specifier(
    specifier: &str,
    from_file: &Path,
    resolution: &SpecifierResolution,
    ctx: &mut ReducerContext<'_>,
) -> Option<FileId> {
    let from_root = specifier.strip_prefix("./")?;
    let set = ctx.file_set?;
    if !set.contains(from_root) {
        return None;
    }
    let resolved = resolve_relative_base(specifier, from_file)?;
    if resolved == from_root {
        return None;
    }
    if let SpecifierResolution::Resolved { file_id } = resolution {
        if is_next_to_importer(file_id.resolve(ctx.interner), &resolved) {
            return None;
        }
    }
    if taken_next_to_importer(specifier, &resolved, from_file, set, ctx) {
        return None;
    }
    Some(FileId::new(ctx.interner.intern(from_root)))
}

impl SpecifierReducer for RootDirsReducer {
    fn name(&self) -> &str {
        "RootDirs"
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
        if !specifier.starts_with("./") {
            return SpecifierResolution::Skip;
        }
        let Some(set) = ctx.file_set else {
            return SpecifierResolution::Skip;
        };
        let Some(resolved) = resolve_relative_base(specifier, from_file) else {
            return SpecifierResolution::Skip;
        };
        if taken_next_to_importer(specifier, &resolved, from_file, set, ctx) {
            return SpecifierResolution::Skip;
        }
        let Some(replay) = self.replay.get(ctx) else {
            return SpecifierResolution::Skip;
        };
        let configured = replay.root_dirs(from_file);
        let found = through_root_dirs(&configured.dirs, &resolved, set);
        match found {
            Some(found) => {
                let file_id = FileId::new(ctx.interner.intern(&found));
                SpecifierResolution::Resolved { file_id }
            }
            None => SpecifierResolution::Skip,
        }
    }
}

const PROBE_EXTENSIONS: [&str; 5] = ["ts", "tsx", "d.ts", "js", "jsx"];

fn candidates(base: &str) -> Vec<String> {
    let mut out = vec![base.to_owned()];
    out.extend(PROBE_EXTENSIONS.iter().map(|ext| format!("{base}.{ext}")));
    out
}

fn first_in_set(base: &str, set: &FxHashSet<String>) -> Option<String> {
    candidates(base).into_iter().find(|path| set.contains(path))
}

fn join(dir: &str, rest: &str) -> String {
    match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (false, true) => dir.to_owned(),
        (false, false) => format!("{dir}/{rest}"),
    }
}

fn normalized(path: &Path) -> String {
    let text = normalize_path(path).to_string_lossy().into_owned();
    if text == "." {
        String::new()
    } else {
        text
    }
}

fn through_root_dirs(dirs: &[String], resolved: &str, set: &FxHashSet<String>) -> Option<String> {
    let root_dirs: Vec<String> = dirs.iter().map(|dir| normalized(Path::new(dir))).collect();
    let target = normalized(Path::new(resolved));
    let (matched, suffix) = root_dirs
        .iter()
        .filter_map(|dir| {
            let rest = if dir.is_empty() {
                target.as_str()
            } else if target == *dir {
                ""
            } else {
                target.strip_prefix(&format!("{dir}/"))?
            };
            Some((dir, rest.to_owned()))
        })
        .max_by_key(|(dir, _)| dir.len())?;
    root_dirs
        .iter()
        .filter(|dir| *dir != matched)
        .find_map(|dir| first_in_set(&join(dir, &suffix), set))
}
