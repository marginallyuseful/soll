//! SpecifierReducer that resolves fully-specified `./` specifiers.
//!
//! The simplest possible reducer: joins a `./` specifier with the folder of
//! the importing file and checks whether the result exists in the file set.
//! No extension probing. A `./` specifier is relative to the importing file
//! only, as in node and tsc, never to the repository root.
//!
//! This is the always-on core reducer in the pipeline, handling the ideal
//! case where imports are fully specified.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::vfs::Vfs;
use soll_core::FileId;

use soll_core::path::normalize_path;

use super::resolve_utils::resolve_relative_base;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves fully-specified `./` specifiers via a single file-set lookup.
///
/// Only handles specifiers starting with `./`. Joins the specifier with the
/// folder of the importing file and checks the file set. A file at the
/// repository root does not match a `./` specifier of a file in another
/// folder. Skips for bare specifiers, `../` relative specifiers, or when no
/// file set is available.
#[derive(Debug)]
pub struct ExactMatchReducer;

impl SpecifierReducer for ExactMatchReducer {
    fn name(&self) -> &str {
        "ExactMatch"
    }

    /// Returns [`CacheScope::Global`] because `compilerOptions.rootDirs` in
    /// the governing `tsconfig.json` can change the result.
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

        // Need a file set for exact-match lookup.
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

        match resolve_through_root_dirs(specifier, from_file, set, ctx.vfs, ctx.root) {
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

fn governing_root_dirs(from_file: &Path, vfs: &dyn Vfs, root: &Path) -> Option<Vec<String>> {
    let mut dir = from_file.parent();
    while let Some(current) = dir {
        let tsconfig = current.join("tsconfig.json");
        let absolute = root.join(&tsconfig);
        if vfs.is_file(&absolute) {
            let content = vfs.read_to_string(&absolute).ok()?;
            let raw: serde_json::Value =
                serde_json::from_str(&soll_core::jsonc::strip_jsonc(&content)).ok()?;
            let entries = raw.get("compilerOptions")?.get("rootDirs")?.as_array()?;
            return Some(
                entries
                    .iter()
                    .filter_map(|entry| entry.as_str())
                    .map(|entry| normalized(&current.join(entry)))
                    .collect(),
            );
        }
        dir = current.parent();
    }
    None
}

fn resolve_through_root_dirs(
    specifier: &str,
    from_file: &Path,
    set: &FxHashSet<String>,
    vfs: &dyn Vfs,
    root: &Path,
) -> Option<String> {
    let resolved = resolve_relative_base(specifier, from_file)?;
    if first_in_set(&resolved, set).is_some() {
        return None;
    }
    let root_dirs = governing_root_dirs(from_file, vfs, root)?;
    let importer_dir = normalized(from_file.parent().unwrap_or(Path::new("")));
    let target = normalized(Path::new(&resolved));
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
