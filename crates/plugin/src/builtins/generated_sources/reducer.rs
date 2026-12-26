use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::{FileId, Vfs, WorkspaceTopology};
use soll_graph::reducer::builtins::resolve_utils::{
    bare_package_name, is_relative_specifier, resolve_relative_base,
};
use soll_graph::reducer::traits::{GraphReducer, SpecifierReducer};
use soll_graph::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
use soll_graph::types::{EdgeKind, FileEdge, FileNode};
use soll_resolver::extension_probing::{
    INDEX_FILES, JS_REMAP, TS_EXTENSIONS, TYPESCRIPT_EXTENSIONS,
};
use soll_resolver::types::PackageJson;
use soll_resolver::typescript::strip_vite_query;

use super::config::GeneratedSourcesConfig;

const SCRIPT_EXTENSIONS: &[&str] = &[".js", ".jsx", ".mjs", ".cjs"];

const SCRIPT_INDEX_FILES: &[&str] = &["index.js", "index.jsx", "index.mjs", "index.cjs"];

pub const GENERATED_OUTPUT: AnnotationKey<bool> =
    AnnotationKey::new("generated-output", TypeTag::Bool);

pub fn probe_candidates(base: &str) -> Vec<String> {
    candidates_with(base, SCRIPT_EXTENSIONS, SCRIPT_INDEX_FILES)
}

fn typescript_candidates(base: &str) -> Vec<String> {
    candidates_with(base, &[], &[])
}

fn candidates_with(base: &str, extensions: &[&str], index_files: &[&str]) -> Vec<String> {
    let mut candidates = vec![base.to_string()];
    if TS_EXTENSIONS
        .iter()
        .any(|extension| base.ends_with(extension))
    {
        return candidates;
    }
    for &(js_extension, ts_extensions) in JS_REMAP {
        if let Some(stem) = base.strip_suffix(js_extension) {
            candidates.extend(
                ts_extensions
                    .iter()
                    .map(|extension| format!("{stem}{extension}")),
            );
            if js_extension == ".js" {
                candidates.extend(INDEX_FILES.iter().map(|index| format!("{stem}/{index}")));
            }
            return candidates;
        }
    }
    candidates.extend(
        TYPESCRIPT_EXTENSIONS
            .iter()
            .chain(extensions)
            .map(|extension| format!("{base}{extension}")),
    );
    candidates.extend(
        INDEX_FILES
            .iter()
            .chain(index_files)
            .map(|index| format!("{base}/{index}")),
    );
    candidates
}

fn directory_entry_exists(ctx: &ReducerContext<'_>, directory: &str) -> bool {
    let manifest = format!("{directory}/package.json");
    if !is_discovered(ctx, &manifest) {
        return false;
    }
    let Ok(package_json) = PackageJson::from_path(&ctx.root.join(&manifest), ctx.vfs) else {
        return false;
    };
    [package_json.main, package_json.types]
        .into_iter()
        .flatten()
        .map(|entry| join_package_path(directory, &entry))
        .any(|entry| {
            probe_candidates(&entry)
                .iter()
                .any(|candidate| is_discovered(ctx, candidate))
        })
}

fn is_discovered(ctx: &ReducerContext<'_>, path: &str) -> bool {
    match ctx.file_set {
        Some(files) => files.contains(path),
        None => ctx.vfs.is_file(&ctx.root.join(path)),
    }
}

fn join_package_path(package_directory: &str, target: &str) -> String {
    let target = target.strip_prefix("./").unwrap_or(target);
    normalize_path(&Path::new(package_directory).join(target))
        .to_string_lossy()
        .into_owned()
}

/// Lists the root-relative paths that an import of a workspace package can resolve to.
///
/// The list follows the order of the reducer: entry fields, then the `exports` map with the
/// `types` condition first, then the plain subpath. A package whose directory fails
/// `keep_directory` gives an empty list.
pub(crate) fn workspace_output_bases(
    specifier: &str,
    topology: &WorkspaceTopology,
    root: &Path,
    vfs: &dyn Vfs,
    keep_directory: impl Fn(&str) -> bool,
) -> Vec<String> {
    let package_name = bare_package_name(specifier);
    let Some(package) = topology.find_by_name(package_name) else {
        return Vec::new();
    };
    let Some(directory) = RootRelativePath::from_absolute(&package.path, root) else {
        return Vec::new();
    };
    let directory = directory.as_str();
    if !keep_directory(directory) {
        return Vec::new();
    }
    let subpath = specifier[package_name.len()..].trim_start_matches('/');
    let package_json = PackageJson::from_path(&package.path.join("package.json"), vfs).ok();
    let exports_key = if subpath.is_empty() {
        ".".to_string()
    } else {
        format!("./{subpath}")
    };

    let mut targets: Vec<String> = Vec::new();
    if subpath.is_empty() {
        targets.extend(package.source_entry.clone());
        targets.extend(package.main_entry.clone());
    }
    if let Some(package_json) = &package_json {
        targets.extend(package_json.resolve_export_types_only(&exports_key));
        targets.extend(package_json.resolve_export(&exports_key));
    }
    if !subpath.is_empty() {
        targets.push(subpath.to_string());
    }
    targets
        .iter()
        .map(|target| join_package_path(directory, target))
        .collect()
}

#[derive(Debug)]
pub struct GeneratedSourcesSpecifierReducer {
    user: Arc<GeneratedSourcesConfig>,
    builtin: Arc<GeneratedSourcesConfig>,
}

fn output_bases(
    config: &GeneratedSourcesConfig,
    specifier: &str,
    from_file: &Path,
    ctx: &ReducerContext<'_>,
) -> Vec<String> {
    if is_relative_specifier(specifier) {
        resolve_relative_base(specifier, from_file)
            .filter(|base| config.can_match_below(base))
            .into_iter()
            .collect()
    } else {
        workspace_output_bases(specifier, ctx.topology, ctx.root, ctx.vfs, |directory| {
            config.can_match_below(directory)
        })
    }
}

fn first_output(
    config: &GeneratedSourcesConfig,
    candidates: Vec<String>,
    ctx: &ReducerContext<'_>,
) -> Option<String> {
    candidates.into_iter().find(|candidate| {
        config
            .sources_for(candidate)
            .is_some_and(|sources| sources.iter().any(|source| is_discovered(ctx, source)))
    })
}

impl GeneratedSourcesSpecifierReducer {
    pub fn new(user: Arc<GeneratedSourcesConfig>, builtin: Arc<GeneratedSourcesConfig>) -> Self {
        Self { user, builtin }
    }

    fn user_output(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &ReducerContext<'_>,
    ) -> Option<String> {
        if self.user.is_empty() {
            return None;
        }
        let candidates: Vec<String> = output_bases(&self.user, specifier, from_file, ctx)
            .iter()
            .flat_map(|base| typescript_candidates(base))
            .collect();
        if candidates
            .iter()
            .any(|candidate| is_discovered(ctx, candidate))
        {
            return None;
        }
        first_output(&self.user, candidates, ctx)
    }

    fn builtin_output(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &ReducerContext<'_>,
    ) -> Option<String> {
        let bases = output_bases(&self.builtin, specifier, from_file, ctx);
        let candidates: Vec<String> = bases
            .iter()
            .flat_map(|base| probe_candidates(base))
            .collect();
        if candidates
            .iter()
            .any(|candidate| is_discovered(ctx, candidate))
            || bases.iter().any(|base| directory_entry_exists(ctx, base))
        {
            return None;
        }
        first_output(&self.builtin, candidates, ctx)
    }
}

impl SpecifierReducer for GeneratedSourcesSpecifierReducer {
    fn name(&self) -> &str {
        "GeneratedSources"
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
        match self.user_output(strip_vite_query(specifier), from_file, ctx) {
            Some(output) => SpecifierResolution::Resolved {
                file_id: FileId::new(ctx.interner.intern(&output)),
            },
            None => SpecifierResolution::Skip,
        }
    }

    fn adds_edges_beside_any_resolution(&self) -> bool {
        true
    }

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let specifier = strip_vite_query(specifier);
        self.builtin_output(specifier, from_file, ctx)
            .map(|output| FileId::new(ctx.interner.intern(&output)))
            .into_iter()
            .collect()
    }
}

#[derive(Debug)]
pub struct GeneratedSourcesGraphReducer {
    config: Arc<GeneratedSourcesConfig>,
}

impl GeneratedSourcesGraphReducer {
    pub fn new(config: Arc<GeneratedSourcesConfig>) -> Self {
        Self { config }
    }
}

impl GraphReducer for GeneratedSourcesGraphReducer {
    fn name(&self) -> &str {
        "GeneratedSources"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let mut visited: FxHashSet<FileId> = FxHashSet::default();
        let mut outputs: Vec<(FileId, String, Vec<String>)> = Vec::new();
        for edge in ctx.graph.edge_arena() {
            if edge.kind == EdgeKind::Unresolved
                || ctx.graph.node(edge.to).is_some()
                || !visited.insert(edge.to)
            {
                continue;
            }
            let path = ctx.interner.resolve(edge.to.0);
            if let Some(sources) = self.config.sources_for(path) {
                outputs.push((edge.to, path.to_string(), sources));
            }
        }

        for (output_id, output_path, sources) in outputs {
            let existing: Vec<String> = sources
                .into_iter()
                .filter(|source| is_discovered(ctx, source))
                .collect();
            if existing.is_empty() {
                continue;
            }
            let mut annotations = Annotations::new();
            annotations.set(&GENERATED_OUTPUT, &true);
            ctx.graph.add_node(FileNode {
                file_id: output_id,
                path: RootRelativePath::new(output_path),
                annotations,
            });
            for source in existing {
                let source_id = FileId::new(ctx.interner.intern(&source));
                if ctx.graph.node(source_id).is_none() {
                    ctx.graph.add_node(FileNode {
                        file_id: source_id,
                        path: RootRelativePath::new(source),
                        annotations: Annotations::new(),
                    });
                }
                ctx.graph.add_edge(FileEdge {
                    from: output_id,
                    to: source_id,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_sources_probe_candidates_of_an_extensionless_base() {
        assert_eq!(
            probe_candidates("src/generated/file_pb"),
            [
                "src/generated/file_pb",
                "src/generated/file_pb.ts",
                "src/generated/file_pb.tsx",
                "src/generated/file_pb.d.ts",
                "src/generated/file_pb.js",
                "src/generated/file_pb.jsx",
                "src/generated/file_pb.mjs",
                "src/generated/file_pb.cjs",
                "src/generated/file_pb/index.ts",
                "src/generated/file_pb/index.tsx",
                "src/generated/file_pb/index.js",
                "src/generated/file_pb/index.jsx",
                "src/generated/file_pb/index.mjs",
                "src/generated/file_pb/index.cjs",
            ]
        );
    }

    #[test]
    fn generated_sources_probe_candidates_of_a_javascript_base() {
        assert_eq!(
            probe_candidates("src/generated/file_pb.js"),
            [
                "src/generated/file_pb.js",
                "src/generated/file_pb.ts",
                "src/generated/file_pb.tsx",
                "src/generated/file_pb.d.ts",
                "src/generated/file_pb/index.ts",
                "src/generated/file_pb/index.tsx",
            ]
        );
    }

    #[test]
    fn generated_sources_probe_candidates_of_a_typescript_base() {
        assert_eq!(
            probe_candidates("src/generated/file_pb.ts"),
            ["src/generated/file_pb.ts"]
        );
    }
}
