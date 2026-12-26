//! SpecifierReducer that resolves fully-specified `./` specifiers.
//!
//! A `./` specifier is relative to the importing file, never to the
//! repository root. When no file is there, the `rootDirs` of the governing
//! configuration are tried. When the configuration cannot be read in full, the
//! specifier is also looked up from the repository root.

use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use soll_core::path::normalize_path;
use soll_core::FileId;
use soll_resolver::ts_replay::RootDirs;

use super::resolve_utils::resolve_relative_base;
use super::ts_replay::SharedReplay;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves fully-specified `./` specifiers via a file-set lookup.
///
/// Only handles specifiers starting with `./`. Joins the specifier with the
/// folder of the importing file and checks the file set. When that misses,
/// the `rootDirs` of the governing tsconfig or jsconfig select the other
/// folders to look in. When that configuration cannot be read in full, the
/// specifier is also looked up from the repository root. Skips for bare
/// specifiers, `../` relative specifiers, or when no file set is available.
#[derive(Debug, Default)]
pub struct ExactMatchReducer {
    replay: Arc<SharedReplay>,
}

impl ExactMatchReducer {
    pub fn sharing(replay: Arc<SharedReplay>) -> Self {
        Self { replay }
    }
}

impl SpecifierReducer for ExactMatchReducer {
    fn name(&self) -> &str {
        "ExactMatch"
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

        if set.contains(&resolved) {
            let file_id = FileId::new(ctx.interner.intern(&resolved));
            return SpecifierResolution::Resolved { file_id };
        }

        if first_in_set(&resolved, set).is_some() {
            return SpecifierResolution::Skip;
        }

        let Some(replay) = self.replay.get(ctx) else {
            return SpecifierResolution::Skip;
        };
        let root_dirs = replay.root_dirs(from_file);
        let found = through_root_dirs(&root_dirs, from_file, &resolved, set).or_else(|| {
            let from_root = &specifier[2..];
            (!root_dirs.determined && set.contains(from_root)).then(|| from_root.to_owned())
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

fn through_root_dirs(
    configured: &RootDirs,
    from_file: &Path,
    resolved: &str,
    set: &FxHashSet<String>,
) -> Option<String> {
    let root_dirs: Vec<String> = configured
        .dirs
        .iter()
        .map(|dir| normalized(Path::new(dir)))
        .collect();
    let importer_dir = normalized(from_file.parent().unwrap_or(Path::new("")));
    let target = normalized(Path::new(resolved));
    let (own_dir, suffix) = root_dirs
        .iter()
        .filter_map(|dir| {
            let inside = dir.is_empty()
                || importer_dir == *dir
                || importer_dir.starts_with(&format!("{dir}/"));
            if !inside {
                return None;
            }
            let rest = if dir.is_empty() {
                target.as_str()
            } else {
                target.strip_prefix(&format!("{dir}/"))?
            };
            Some((dir, rest.to_owned()))
        })
        .max_by_key(|(dir, _)| dir.len())?;
    root_dirs
        .iter()
        .filter(|dir| *dir != own_dir)
        .find_map(|dir| first_in_set(&join(dir, &suffix), set))
}
