//! `StylesheetLoadEdgeReducer` adds an edge from a Sass or Less file to each file that its load rules name.

use std::path::{Path, PathBuf};

use soll_core::path::normalize_path;
use soll_core::{Diagnostic, ErrorCode, FileId, ModuleSpecifier};
use soll_facts::custom::stylesheet_load_paths::{
    names_preprocessor_options, stylesheet_load_paths,
};
use soll_facts::stylesheet::{Dialect, IMPORT_MARK, STYLESHEET_LOADS};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// Adds an edge from a `.scss` or `.less` file to each file that its `@use`, `@forward` and `@import` rules load.
///
/// The lookup follows the compilers. A specifier resolves against the directory of the
/// importing file first, then against the load paths of the nearest Vite or Vitest config
/// above the importer, in the order of the config. The first directory with a match wins,
/// and the reducer links each match of that directory. Sass tries `name.scss`, `name.sass`,
/// `name.css`, the same names with a leading underscore, then `name/index` and
/// `name/_index` with those extensions. An `@import` also reads the import-only files
/// `name.import.ext` and `_name.import.ext`, which the compiler uses in place of the plain
/// file, so the reducer links both. `@use` and `@forward` never read them. Less appends `.less` to a specifier. The reducer
/// only adds edges. An edge that another reducer added stays as it is.
#[derive(Debug, Default)]
pub struct StylesheetLoadEdgeReducer;

impl StylesheetLoadEdgeReducer {
    /// Creates a new `StylesheetLoadEdgeReducer`.
    pub fn new() -> Self {
        Self
    }
}

struct ConfigPaths {
    directory: String,
    scss: Vec<String>,
    less: Vec<String>,
}

impl GraphReducer for StylesheetLoadEdgeReducer {
    fn name(&self) -> &str {
        "StylesheetLoadEdges"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let mut stylesheets: Vec<(FileId, String, Vec<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_, fact)| {
                let loads = fact.annotations.get(&STYLESHEET_LOADS)?;
                Some((fact.file_id, fact.path.as_str().to_owned(), loads))
            })
            .collect();
        stylesheets.sort_by(|left, right| left.1.cmp(&right.1));
        let directories: Vec<String> = stylesheets
            .iter()
            .map(|(_, path, _)| parent_of(path))
            .collect();
        if stylesheets.is_empty() {
            return;
        }
        let configs = config_paths(ctx, &directories);
        for (from, path, loads) in &stylesheets {
            let Some(dialect) = Dialect::of_path(path) else {
                continue;
            };
            let directory = parent_of(path);
            let mut stages: Vec<String> = vec![directory.clone()];
            for config in &configs {
                if is_below(&directory, &config.directory) {
                    let paths = match dialect {
                        Dialect::Scss => &config.scss,
                        Dialect::Less => &config.less,
                    };
                    stages.extend(paths.iter().map(|path| join(&config.directory, path)));
                }
            }
            for load in loads {
                let (specifier, importing) = match load.strip_prefix(IMPORT_MARK) {
                    Some(specifier) => (specifier, true),
                    None => (load.as_str(), false),
                };
                link(ctx, *from, specifier, dialect, importing, &stages);
            }
        }
        drop_annotations(ctx);
    }
}

fn config_paths(
    ctx: &mut ReducerContext<'_>,
    stylesheet_directories: &[String],
) -> Vec<ConfigPaths> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut unread: Vec<(String, bool)> = Vec::new();
    for (_, fact) in ctx.facts.iter() {
        let path = fact.path.as_str();
        let name = path.rsplit('/').next().unwrap_or(path);
        let read = name.starts_with("vite.config.") || name.starts_with("vitest.config.");
        let other = !read && (name.starts_with("vitest.workspace.") || name.contains(".config."));
        if !(read || other) {
            continue;
        }
        let Ok(source) = ctx.vfs.read_to_string(&ctx.root.join(path)) else {
            continue;
        };
        if other {
            if source.contains("preprocessorOptions") && names_preprocessor_options(path, &source) {
                unread.push((path.to_owned(), !name.starts_with("vite")));
            }
            continue;
        }
        let entries = stylesheet_load_paths(path, &source);
        if !entries.is_empty() {
            found.push((path.to_owned(), entries));
        }
    }
    unread.sort();
    for (file, root_unknown) in unread {
        let directory = parent_of(&file);
        if !root_unknown
            && !stylesheet_directories
                .iter()
                .any(|stylesheet| is_below(stylesheet, &directory))
        {
            continue;
        }
        ctx.diagnostics.push(
            Diagnostic::new(
                ErrorCode::UnresolvedImport,
                "cannot read the load paths of css.preprocessorOptions in a config with this name; \
                 a stylesheet that loads a file from them has no edge to it, so run the full suite",
            )
            .with_file(file),
        );
    }
    found.sort_by(|left, right| left.0.cmp(&right.0));
    let mut configs: Vec<ConfigPaths> = Vec::new();
    for (file, entries) in found {
        let mut config = ConfigPaths {
            directory: parent_of(&file),
            scss: Vec::new(),
            less: Vec::new(),
        };
        let used = stylesheet_directories
            .iter()
            .any(|directory| is_below(directory, &config.directory));
        for entry in entries {
            if let Some(computed) = entry.strip_prefix('!') {
                if !used {
                    continue;
                }
                let (dialect, text) = computed.split_once(':').unwrap_or((computed, ""));
                ctx.diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::UnresolvedImport,
                        format!(
                            "cannot read the {dialect} load paths '{text}' of css.preprocessorOptions as static paths; \
                             a stylesheet that loads a file from them has no edge to it, so run the full suite"
                        ),
                    )
                    .with_file(file.clone()),
                );
            } else if let Some((dialect, path)) = entry.split_once(':') {
                match dialect {
                    "scss" => config.scss.push(path.to_owned()),
                    "less" => config.less.push(path.to_owned()),
                    _ => {}
                }
            }
        }
        configs.push(config);
    }
    configs.sort_by_key(|config| std::cmp::Reverse(config.directory.len()));
    configs
}

fn parent_of(path: &str) -> String {
    path.rsplit_once('/')
        .map_or_else(String::new, |(parent, _)| parent.to_owned())
}

fn is_below(directory: &str, ancestor: &str) -> bool {
    ancestor.is_empty()
        || directory == ancestor
        || directory
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn join(directory: &str, path: &str) -> String {
    let joined: PathBuf = Path::new(directory).join(path);
    normalize_path(&joined)
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_owned()
}

fn exists(ctx: &ReducerContext<'_>, path: &str) -> bool {
    match ctx.file_set {
        Some(set) => set.contains(path),
        None => ctx.vfs.is_file(&ctx.root.join(path)),
    }
}

fn link(
    ctx: &mut ReducerContext<'_>,
    from: FileId,
    specifier: &str,
    dialect: Dialect,
    importing: bool,
    stages: &[String],
) {
    if specifier.starts_with('/') {
        return;
    }
    for stage in stages {
        let hits = lookup(ctx, stage, specifier, dialect, importing);
        if hits.is_empty() {
            continue;
        }
        for hit in hits {
            let to = FileId::new(ctx.interner.intern(&hit));
            if to == from
                || ctx.graph.node(to).is_none()
                || ctx.graph.imports(from).any(|edge| edge.to == to)
            {
                continue;
            }
            let raw = ModuleSpecifier(ctx.interner.intern(specifier));
            ctx.graph.add_edge(FileEdge {
                from,
                to,
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: Some(raw),
            });
        }
        return;
    }
}

fn lookup(
    ctx: &ReducerContext<'_>,
    directory: &str,
    specifier: &str,
    dialect: Dialect,
    importing: bool,
) -> Vec<String> {
    let base = join(directory, specifier);
    let (parent, name) = base
        .rsplit_once('/')
        .map_or(("", base.as_str()), |(parent, name)| (parent, name));
    let at = |file: &str| {
        if parent.is_empty() {
            file.to_owned()
        } else {
            format!("{parent}/{file}")
        }
    };
    let existing = |candidates: Vec<String>| -> Vec<String> {
        candidates
            .into_iter()
            .filter(|candidate| exists(ctx, candidate))
            .collect()
    };
    match dialect {
        Dialect::Less => existing(vec![base.clone(), format!("{base}.less")]),
        Dialect::Scss => {
            let extension = [".scss", ".sass", ".css"]
                .into_iter()
                .find(|extension| name.ends_with(extension));
            let files = match extension {
                Some(extension) => {
                    let mut files = vec![at(name), at(&format!("_{name}"))];
                    if importing && extension != ".css" {
                        let stem = &name[..name.len() - extension.len()];
                        files.extend(
                            import_only_names(stem, &[&extension[1..]]).map(|file| at(&file)),
                        );
                    }
                    files
                }
                None => {
                    let mut files: Vec<String> =
                        sass_names(name).into_iter().map(|file| at(&file)).collect();
                    if importing {
                        files.extend(
                            import_only_names(name, &SASS_EXTENSIONS).map(|file| at(&file)),
                        );
                    }
                    files
                }
            };
            let found = existing(files);
            if !found.is_empty() || extension.is_some() {
                return found;
            }
            let mut index_files: Vec<String> = sass_names("index")
                .into_iter()
                .chain(sass_names("_index"))
                .collect();
            if importing {
                index_files.extend(import_only_names("index", &SASS_EXTENSIONS));
            }
            existing(
                index_files
                    .into_iter()
                    .map(|file| format!("{base}/{file}"))
                    .collect(),
            )
        }
    }
}

const SASS_EXTENSIONS: [&str; 3] = ["scss", "sass", "css"];

fn import_only_names<'a>(
    stem: &'a str,
    extensions: &'a [&'a str],
) -> impl Iterator<Item = String> + 'a {
    ["", "_"].into_iter().flat_map(move |prefix| {
        extensions
            .iter()
            .map(move |extension| format!("{prefix}{stem}.import.{extension}"))
    })
}

fn sass_names(name: &str) -> Vec<String> {
    let mut names = Vec::new();
    for prefix in ["", "_"] {
        for extension in ["scss", "sass", "css"] {
            names.push(format!("{prefix}{name}.{extension}"));
        }
    }
    names
}

fn drop_annotations(ctx: &mut ReducerContext<'_>) {
    let carriers: Vec<FileId> = ctx
        .graph
        .nodes_by_path()
        .filter(|node| node.annotations.has(&STYLESHEET_LOADS))
        .map(|node| node.file_id)
        .collect();
    for id in carriers {
        if let Some(node) = ctx.graph.node_mut(id) {
            node.annotations.remove(&STYLESHEET_LOADS);
        }
    }
}
