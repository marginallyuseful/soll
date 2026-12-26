use std::path::Path;
use std::sync::{Arc, OnceLock};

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
    folders_with_root_dirs_config: OnceLock<FxHashSet<String>>,
}

impl RootDirsReducer {
    pub fn sharing(replay: Arc<SharedReplay>) -> Self {
        Self {
            replay,
            folders_with_root_dirs_config: OnceLock::new(),
        }
    }

    fn config_above_may_name_root_dirs(
        &self,
        from_file: &Path,
        set: &FxHashSet<String>,
        ctx: &ReducerContext<'_>,
    ) -> bool {
        let folders = self.folders_with_root_dirs_config.get_or_init(|| {
            set.iter()
                .filter(|path| is_config(path))
                .filter(|path| {
                    ctx.vfs
                        .read_to_string(&ctx.root.join(path))
                        .is_ok_and(|text| text.trim().is_empty() || text.contains("rootDirs"))
                })
                .map(|path| folder_of(path).to_owned())
                .collect()
        });
        let importer_dir = normalized(from_file.parent().unwrap_or(Path::new("")));
        let mut dir = importer_dir.as_str();
        loop {
            if folders.contains(dir) {
                return true;
            }
            if dir.is_empty() {
                return false;
            }
            dir = folder_of(dir);
        }
    }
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
        let in_own_folder = candidates(&resolved)
            .iter()
            .any(|path| set.contains(path) || ctx.vfs.is_file(&ctx.root.join(path)));
        if in_own_folder
            || matches!(
                ExtensionProbeReducer::new().resolve_specifier(specifier, from_file, ctx),
                SpecifierResolution::Resolved { .. }
            )
        {
            return SpecifierResolution::Skip;
        }
        let Some(replay) = self.replay.get(ctx) else {
            return SpecifierResolution::Skip;
        };
        let configured = replay.root_dirs(from_file);
        let from_root = &specifier[2..];
        let found = through_root_dirs(&configured.dirs, &resolved, set).or_else(|| {
            let looks_at_root = set.contains(from_root)
                && (!configured.determined
                    || self.config_above_may_name_root_dirs(from_file, set, ctx));
            looks_at_root.then(|| from_root.to_owned())
        });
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

fn is_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with("tsconfig") || name.starts_with("jsconfig")) && name.ends_with(".json")
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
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
