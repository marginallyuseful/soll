use std::fmt;
use std::path::Path;
use std::sync::OnceLock;

use rustc_hash::FxHashSet;
use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::FileId;
use soll_discovery::IgnoreRules;
use soll_resolver::extension_probing::probe_extensions_with_set;
use soll_resolver::types::PackageJson;

use super::resolve_utils::{bare_package_name, resolve_relative_base};
use crate::reducer::types::ReducerContext;

const SOURCE_DIRECTORY: &str = "src";

struct Rules(IgnoreRules);

impl fmt::Debug for Rules {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IgnoreRules")
    }
}

#[derive(Debug, Default)]
pub struct BuildOutputSources {
    rules: OnceLock<Rules>,
}

impl BuildOutputSources {
    pub fn source_of_relative(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
        let base = resolve_relative_base(specifier, from_file)?;
        self.source_of_output(&base, ctx)
    }

    pub fn source_of_workspace_import(
        &self,
        specifier: &str,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
        let package = ctx.topology.find_by_name(bare_package_name(specifier))?;
        let directory = RootRelativePath::from_absolute(&package.path, ctx.root)?;
        let subpath = specifier[bare_package_name(specifier).len()..].trim_start_matches('/');
        let key = if subpath.is_empty() {
            ".".to_string()
        } else {
            format!("./{subpath}")
        };
        let manifest = PackageJson::from_path(&package.path.join("package.json"), ctx.vfs).ok()?;
        let mut targets = vec![manifest.resolve_export(&key)];
        if subpath.is_empty() {
            targets.push(manifest.main);
        }
        targets.into_iter().flatten().find_map(|target| {
            let joined = Path::new(directory.as_str()).join(target.trim_start_matches("./"));
            let base = normalize_path(&joined).to_string_lossy().into_owned();
            self.source_of_output(&base, ctx)
        })
    }

    fn source_of_output(&self, base: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
        let files = ctx.file_set?;
        let rules = self.rules(files, ctx.root);
        let directory = rules.ignored_prefix(base)?;
        if directory == base || directory.split('/').any(|part| part == "node_modules") {
            return None;
        }
        let rest = base[directory.len()..].trim_start_matches('/');
        let rest = rest.strip_suffix(".d.ts").unwrap_or(rest);
        let package_directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        let below_source = |path: &str| {
            if package_directory.is_empty() {
                format!("{SOURCE_DIRECTORY}/{path}")
            } else {
                format!("{package_directory}/{SOURCE_DIRECTORY}/{path}")
            }
        };
        let leaf = Path::new(rest).file_stem().and_then(|stem| stem.to_str());
        let mut candidates = vec![below_source(rest)];
        if let Some(leaf) = leaf.filter(|leaf| *leaf != "index") {
            candidates.push(below_source(&format!("{leaf}/index")));
        }
        candidates.push(below_source("index"));
        let source = candidates.iter().find_map(|candidate| {
            if files.contains(candidate) {
                Some(candidate.clone())
            } else {
                probe_extensions_with_set(candidate, files)
            }
        })?;
        Some(FileId::new(ctx.interner.intern(&source)))
    }

    fn rules(&self, files: &FxHashSet<String>, root: &Path) -> &IgnoreRules {
        &self
            .rules
            .get_or_init(|| {
                let ignore_files: Vec<String> = files
                    .iter()
                    .filter(|file| *file == ".gitignore" || file.ends_with("/.gitignore"))
                    .cloned()
                    .collect();
                Rules(IgnoreRules::load(root, &ignore_files))
            })
            .0
    }
}
