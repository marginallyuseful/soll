use rustc_hash::FxHashSet;
use soll_core::{Diagnostic, ErrorCode, FileId};
use soll_facts::custom::import_pattern::{IMPORT_PATTERNS, PACKAGE_FILE_PREFIX};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

const UNMATCHED_HELP: &str =
    "no discovered file matches the pattern of this import, so the import has no edge";

#[derive(Debug, Default)]
pub struct ImportPatternsReducer;

impl ImportPatternsReducer {
    pub fn new() -> Self {
        Self
    }
}

struct Site {
    importer: FileId,
    path: String,
    patterns: Vec<String>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn anchored(directory: &str, pattern: &str) -> Option<Vec<String>> {
    let mut parts: Vec<String> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    for part in pattern.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part.to_owned()),
        }
    }
    Some(parts)
}

fn segment_matches(pattern: &str, text: &str) -> bool {
    let mut pieces = pattern.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut pieces: Vec<&str> = pieces.collect();
    let Some(last) = pieces.pop() else {
        return rest.is_empty();
    };
    for piece in pieces {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

fn matches_glob(segments: &[String], path: &str) -> bool {
    let mut parts = path.split('/');
    segments.iter().all(|segment| {
        parts
            .next()
            .is_some_and(|part| segment_matches(segment, part))
    }) && parts.next().is_none()
}

fn glob_targets(files: &FxHashSet<String>, importer: &str, pattern: &str) -> Vec<String> {
    let Some(segments) = anchored(parent(importer), pattern) else {
        return Vec::new();
    };
    let fixed: Vec<&String> = segments
        .iter()
        .take_while(|segment| !segment.contains('*'))
        .collect();
    let directory = fixed
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join("/");
    files
        .iter()
        .filter(|path| {
            (directory.is_empty() || path.starts_with(&format!("{directory}/")))
                && matches_glob(&segments, path)
        })
        .cloned()
        .collect()
}

fn package_directory(ctx: &ReducerContext<'_>, importer: &str) -> Option<String> {
    let mut current = parent(importer);
    while !current.is_empty() {
        if ctx
            .vfs
            .is_file(&ctx.root.join(current).join("package.json"))
        {
            return Some(current.to_owned());
        }
        current = parent(current);
    }
    None
}

fn package_file_targets(files: &FxHashSet<String>, directory: &str, name: &str) -> Vec<String> {
    let prefix = format!("{directory}/");
    let suffix = format!("/{name}");
    files
        .iter()
        .filter(|path| {
            path.strip_prefix(&prefix)
                .is_some_and(|rest| rest == name || rest.ends_with(&suffix))
        })
        .cloned()
        .collect()
}

impl GraphReducer for ImportPatternsReducer {
    fn name(&self) -> &str {
        "ImportPatterns"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let sites: Vec<Site> = ctx
            .graph
            .nodes_by_path()
            .filter_map(|node| {
                let patterns = node.annotations.get_strs(&IMPORT_PATTERNS)?;
                (!patterns.is_empty()).then(|| Site {
                    importer: node.file_id,
                    path: node.path.as_str().to_owned(),
                    patterns: patterns.into_iter().map(str::to_owned).collect(),
                })
            })
            .collect();
        let Some(files) = ctx.file_set else {
            return;
        };
        let mut edges = Vec::new();
        let mut diagnostics = Vec::new();
        for site in &sites {
            for pattern in &site.patterns {
                let targets = match pattern.strip_prefix(PACKAGE_FILE_PREFIX) {
                    Some(name) => package_directory(ctx, &site.path)
                        .map(|directory| package_file_targets(files, &directory, name))
                        .unwrap_or_default(),
                    None => glob_targets(files, &site.path, pattern),
                };
                let mut linked = false;
                for target in targets {
                    let target = FileId::new(ctx.interner.intern(&target));
                    if target == site.importer || ctx.graph.node(target).is_none() {
                        continue;
                    }
                    linked = true;
                    edges.push(FileEdge {
                        from: site.importer,
                        to: target,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                        raw_specifier: None,
                    });
                }
                if !linked {
                    diagnostics.push(
                        Diagnostic::new(
                            ErrorCode::UnresolvedImport,
                            format!(
                                "cannot resolve 'import({pattern})' from '{}': no discovered file matches the pattern",
                                site.path
                            ),
                        )
                        .with_file(site.path.clone())
                        .with_help(UNMATCHED_HELP),
                    );
                }
            }
        }
        for edge in edges {
            ctx.graph.add_edge(edge);
        }
        for diagnostic in diagnostics {
            ctx.diagnostics.push(diagnostic);
        }
        let carriers: Vec<FileId> = sites.iter().map(|site| site.importer).collect();
        for id in carriers {
            if let Some(node) = ctx.graph.node_mut(id) {
                node.annotations.remove(&IMPORT_PATTERNS);
            }
        }
    }
}
