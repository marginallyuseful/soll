use std::fmt;
use std::path::Path;
use std::sync::OnceLock;

use rustc_hash::FxHashSet;
use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::FileId;
use soll_discovery::IgnoreRules;
use soll_resolver::extension_probing::probe_extensions_with_set;
use soll_resolver::types::PackageJson;

use soll_resolver::typescript::strip_vite_query;

use super::resolve_utils::{
    bare_package_name, is_relative_specifier, is_script_file, resolve_relative_base,
};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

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
        self.source_of_output(&base, false, ctx)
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
            self.source_of_output(&base, true, ctx)
        })
    }

    pub fn source_of_path(&self, path: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
        self.source_of_output(path, false, ctx)
    }

    pub fn source_of_declared_output(
        &self,
        path: &str,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
        let files = ctx.file_set?;
        let directory = self.rules(files, ctx.root).ignored_prefix(path)?;
        if directory == path || directory.split('/').any(|part| part == "node_modules") {
            return None;
        }
        let package_directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        let manifest_path = if package_directory.is_empty() {
            "package.json".to_string()
        } else {
            format!("{package_directory}/package.json")
        };
        let content = ctx.vfs.read_to_string(&ctx.root.join(manifest_path)).ok()?;
        let manifest: serde_json::Value = serde_json::from_str(&content).ok()?;
        let declared = declared_outputs(&manifest).into_iter().any(|output| {
            let joined = Path::new(package_directory).join(output.trim_start_matches("./"));
            normalize_path(&joined).to_string_lossy() == path
        });
        if !declared {
            return None;
        }
        let entry = if package_directory.is_empty() {
            format!("{SOURCE_DIRECTORY}/index")
        } else {
            format!("{package_directory}/{SOURCE_DIRECTORY}/index")
        };
        let source = probe_extensions_with_set(&entry, files)?;
        Some(FileId::new(ctx.interner.intern(&source)))
    }

    pub fn is_ignored_output(&self, path: &str, ctx: &ReducerContext<'_>) -> bool {
        let Some(files) = ctx.file_set else {
            return false;
        };
        self.rules(files, ctx.root)
            .ignored_prefix(path)
            .is_some_and(|directory| {
                directory != path && !directory.split('/').any(|part| part == "node_modules")
            })
    }

    fn source_of_output(
        &self,
        base: &str,
        entry_fallbacks: bool,
        ctx: &mut ReducerContext<'_>,
    ) -> Option<FileId> {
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
        let mut candidates = vec![below_source(rest)];
        if entry_fallbacks {
            let leaf = Path::new(rest).file_stem().and_then(|stem| stem.to_str());
            if let Some(leaf) = leaf.filter(|leaf| *leaf != "index") {
                candidates.push(below_source(&format!("{leaf}/index")));
            }
            candidates.push(below_source("index"));
        }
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

const MANIFEST_OUTPUT_FIELDS: [&str; 6] =
    ["main", "module", "browser", "unpkg", "jsdelivr", "exports"];

fn declared_outputs(manifest: &serde_json::Value) -> Vec<&str> {
    fn collect<'a>(value: &'a serde_json::Value, outputs: &mut Vec<&'a str>) {
        match value {
            serde_json::Value::String(output) => outputs.push(output),
            serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, outputs)),
            serde_json::Value::Object(map) => {
                for (_, item) in soll_core::json::sorted_entries(map) {
                    collect(item, outputs);
                }
            }
            _ => {}
        }
    }
    let mut outputs = Vec::new();
    for field in MANIFEST_OUTPUT_FIELDS {
        if let Some(value) = manifest.get(field) {
            collect(value, &mut outputs);
        }
    }
    outputs
}

#[derive(Debug, Default)]
pub struct BuildOutputReducer {
    sources: BuildOutputSources,
}

impl BuildOutputReducer {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SpecifierReducer for BuildOutputReducer {
    fn name(&self) -> &str {
        "BuildOutput"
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
        if !is_script_file(from_file) || !is_relative_specifier(specifier) {
            return SpecifierResolution::Skip;
        }
        let Some(files) = ctx.file_set else {
            return SpecifierResolution::Skip;
        };
        let Some(literal) = resolve_relative_base(specifier, from_file) else {
            return SpecifierResolution::Skip;
        };
        if files.contains(&literal) || probe_extensions_with_set(&literal, files).is_some() {
            return SpecifierResolution::Skip;
        }
        match self.sources.source_of_relative(specifier, from_file, ctx) {
            Some(file_id) => SpecifierResolution::Resolved { file_id },
            None => SpecifierResolution::Skip,
        }
    }
}
