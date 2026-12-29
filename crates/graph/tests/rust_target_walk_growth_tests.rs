use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use soll_core::annotations::Annotations;
use soll_core::{category::Language, FileCategory};
use soll_core::{
    DiagnosticBag, FileId, Interner, MemoryFs, ModuleSpecifier, RootRelativePath, WorkspacePackage,
    WorkspaceTopology,
};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_parser::rust::RUST_KIND;
use soll_parser::types::ParsedFile;

const MODULES: usize = 40;
const USES: usize = 40;
const WIDE: usize = 40;

struct Run {
    time: Duration,
    edges: usize,
}

fn kinds_of(entries: &[(String, &str)]) -> Annotations {
    let kinds: HashMap<String, String> = entries
        .iter()
        .map(|(name, kind)| (name.clone(), (*kind).to_string()))
        .collect();
    let mut annotations = Annotations::new();
    annotations.set_map(&RUST_KIND, &kinds);
    annotations
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Shared,
    Unique,
    SameName,
    SubModule,
    InlineOne,
    SubModuleVariant,
    InlineOneVariant,
    NoPrefix,
    WideInline,
}

fn run_with_targets(targets: usize, shape: Shape, uses_per_module: usize) -> Run {
    let unique = shape == Shape::Unique;
    let same_name = !matches!(shape, Shape::Shared | Shape::Unique | Shape::WideInline);
    let sub_module = matches!(shape, Shape::SubModule | Shape::SubModuleVariant);
    let inline_one = matches!(shape, Shape::InlineOne | Shape::InlineOneVariant);
    let mut interner = Interner::new();
    let mut vfs = MemoryFs::new();
    let mut graph = ImportGraph::default();
    let mut facts = FactsMap::new();
    let mut files: Vec<(String, Annotations)> = Vec::new();
    let mut declarations: Vec<(String, String, String)> = Vec::new();
    let mut unresolved: Vec<(String, String)> = Vec::new();
    vfs.add_file(
        "/p/crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    files.push(("crates/alpha/src/lib.rs".to_string(), Annotations::new()));
    for target in 0..targets {
        let path = format!("crates/alpha/tests/t{target}.rs");
        let mut entries = vec![("common".to_string(), "ModDeclaration")];
        declarations.push((
            path.clone(),
            "crates/alpha/tests/common/mod.rs".to_string(),
            "common".to_string(),
        ));
        if unique {
            let own = format!("crates/alpha/tests/h{target}/mod.rs");
            entries.push((format!("h{target}"), "ModDeclaration"));
            declarations.push((path.clone(), own.clone(), format!("h{target}")));
            files.push((own, Annotations::new()));
        }
        if shape == Shape::WideInline {
            let left = target % WIDE;
            let right = (left + 1 + target / WIDE) % WIDE;
            for name in (0..WIDE).filter(|name| *name != left && *name != right) {
                let own = format!("crates/alpha/tests/h/z{name}.rs");
                let nested = format!("mod h::z{name}");
                entries.push((nested.clone(), "ModDeclaration"));
                declarations.push((path.clone(), own.clone(), nested));
                if target == 0 {
                    files.push((own, Annotations::new()));
                }
            }
        } else if inline_one && target == 0 {
            let own = "crates/alpha/tests/h/z.rs".to_string();
            entries.push(("mod h::z".to_string(), "ModDeclaration"));
            declarations.push((path.clone(), own.clone(), "mod h::z".to_string()));
            files.push((own, Annotations::new()));
        } else if same_name {
            let own = format!("crates/alpha/tests/x/h{target}.rs");
            entries.push(("h".to_string(), "ModDeclaration"));
            declarations.push((path.clone(), own.clone(), "h".to_string()));
            if shape == Shape::NoPrefix && target == 0 {
                let names: Vec<(String, &str)> = (0..MODULES)
                    .map(|name| (format!("a{name}"), "ModDeclaration"))
                    .collect();
                for name in 0..MODULES {
                    let middle = "crates/alpha/tests/x/y.rs".to_string();
                    declarations.push((own.clone(), middle.clone(), format!("a{name}")));
                    declarations.push((
                        middle,
                        format!("crates/alpha/tests/x/z{name}.rs"),
                        format!("a{name}"),
                    ));
                    files.push((
                        format!("crates/alpha/tests/x/z{name}.rs"),
                        Annotations::new(),
                    ));
                }
                files.push(("crates/alpha/tests/x/y.rs".to_string(), kinds_of(&names)));
                files.push((own, kinds_of(&names)));
            } else if sub_module {
                let sub = format!("crates/alpha/tests/x/s{target}.rs");
                declarations.push((own.clone(), sub.clone(), "sub".to_string()));
                files.push((own, kinds_of(&[("sub".to_string(), "ModDeclaration")])));
                files.push((sub, Annotations::new()));
            } else {
                files.push((own, Annotations::new()));
            }
        }
        files.push((path, kinds_of(&entries)));
    }
    let names: Vec<(String, &str)> = (0..MODULES)
        .map(|module| (format!("m{module}"), "ModDeclaration"))
        .collect();
    files.push((
        "crates/alpha/tests/common/mod.rs".to_string(),
        kinds_of(&names),
    ));
    for module in 0..MODULES {
        let path = format!("crates/alpha/tests/common/m{module}.rs");
        declarations.push((
            "crates/alpha/tests/common/mod.rs".to_string(),
            path.clone(),
            format!("m{module}"),
        ));
        let next = (module + 1) % MODULES;
        let uses: Vec<(String, &str)> = (0..uses_per_module)
            .map(|step| {
                let specifier = if shape == Shape::WideInline {
                    format!("h::X{module}_{step}")
                } else if shape == Shape::NoPrefix {
                    format!("h::a{module}::a{step}")
                } else if shape == Shape::SubModuleVariant {
                    format!("h::sub::E{module}_{step}::V{module}_{step}")
                } else if shape == Shape::InlineOneVariant {
                    format!("h::E{module}_{step}::V{module}_{step}")
                } else if shape == Shape::SubModule {
                    format!("h::sub::f{module}_{step}")
                } else if same_name {
                    format!("h::f{module}_{step}")
                } else {
                    format!("common::m{next}::f{next}_{step}")
                };
                (specifier, "CrateRelative")
            })
            .collect();
        for (specifier, _) in &uses {
            unresolved.push((path.clone(), specifier.clone()));
        }
        files.push((path, kinds_of(&uses)));
    }
    for (file, annotations) in files {
        vfs.add_file(&format!("/p/{file}"), "");
        let path = RootRelativePath::new(file);
        let file_id = FileId::from_root_relative(&path, &mut interner);
        graph.add_node(FileNode {
            file_id,
            path: path.clone(),
            annotations: annotations.clone(),
        });
        facts.insert(FileFact {
            file_id,
            path,
            category: FileCategory::Source(Language::Rust),
            content_hash: ContentHash::from_bytes(b"stub"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations,
        });
    }
    for (from, to, name) in declarations {
        let from = FileId::from_root_relative(&RootRelativePath::new(from), &mut interner);
        let to = FileId::from_root_relative(&RootRelativePath::new(to), &mut interner);
        graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: Some(ModuleSpecifier::new(interner.intern(&name))),
        });
    }
    for (from, name) in unresolved {
        let from = FileId::from_root_relative(&RootRelativePath::new(from), &mut interner);
        graph.add_edge(FileEdge {
            from,
            to: from,
            kind: EdgeKind::Unresolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: Some(ModuleSpecifier::new(interner.intern(&name))),
        });
    }
    let topology = WorkspaceTopology::new(
        PathBuf::from("/p"),
        vec![WorkspacePackage {
            name: "alpha".to_string(),
            path: PathBuf::from("crates/alpha"),
            main_entry: None,
            source_entry: Some("src/lib.rs".to_string()),
        }],
    );
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let time;
    {
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/p"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };
        let start = Instant::now();
        RustPathEdgeReducer::new().reduce(&mut ctx);
        time = start.elapsed();
    }
    let edges = (0..MODULES)
        .map(|module| {
            let from = FileId::from_root_relative(
                &RootRelativePath::new(format!("crates/alpha/tests/common/m{module}.rs")),
                &mut interner,
            );
            graph
                .imports(from)
                .filter(|edge| edge.raw_specifier.is_none())
                .count()
        })
        .sum();
    Run { time, edges }
}

fn best_of_three(targets: usize, shape: Shape) -> Run {
    best_with_uses(targets, shape, USES)
}

fn best_with_uses(targets: usize, shape: Shape, uses_per_module: usize) -> Run {
    let mut best = run_with_targets(targets, shape, uses_per_module);
    for _ in 0..2 {
        let run = run_with_targets(targets, shape, uses_per_module);
        if run.time < best.time {
            best.time = run.time;
        }
    }
    best
}

fn assert_flat_growth(unique: bool) {
    let shape = if unique { Shape::Unique } else { Shape::Shared };
    let few = best_of_three(8, shape);
    let many = best_of_three(160, shape);

    assert_eq!(
        few.edges, MODULES,
        "every module has the edge to the module that its uses name"
    );
    assert_eq!(many.edges, few.edges);
    assert!(
        many.time < few.time * 6,
        "160 targets took {:?}, 8 targets took {:?}",
        many.time,
        few.time
    );
}

#[test]
fn the_walk_of_a_shared_module_does_not_grow_with_the_targets_that_share_it() {
    assert_flat_growth(false);
}

#[test]
fn the_walk_of_a_shared_module_does_not_grow_with_targets_that_declare_other_modules() {
    assert_flat_growth(true);
}

#[test]
fn the_walk_of_targets_that_declare_one_name_in_different_files_grows_linearly() {
    let few = best_of_three(8, Shape::SameName);
    let many = best_of_three(160, Shape::SameName);

    assert_eq!(
        few.edges,
        MODULES * 8,
        "every module has an edge to the file of each target"
    );
    assert_eq!(many.edges, MODULES * 160);
    assert!(
        many.time < few.time * 60,
        "160 targets took {:?}, 8 targets took {:?}",
        many.time,
        few.time
    );
}

fn assert_flat_in_specifiers(shape: Shape, edges: usize) {
    let one = best_with_uses(160, shape, 1);
    let many = best_with_uses(160, shape, 40);

    assert_eq!(one.edges, edges);
    assert_eq!(many.edges, edges);
    assert!(
        many.time < one.time * 8,
        "40 specifiers per module took {:?}, 1 specifier per module took {:?}",
        many.time,
        one.time
    );
}

#[test]
fn the_walk_of_specifiers_below_one_nested_module_does_not_grow_with_the_specifiers() {
    assert_flat_in_specifiers(Shape::SubModule, MODULES * 160);
}

#[test]
fn the_walk_of_specifiers_below_one_name_with_an_inline_target_does_not_grow_with_the_specifiers() {
    assert_flat_in_specifiers(Shape::InlineOne, MODULES * 159);
}

#[test]
fn the_walk_of_variant_paths_below_one_nested_module_does_not_grow_with_the_specifiers() {
    assert_flat_in_specifiers(Shape::SubModuleVariant, MODULES * 160);
}

#[test]
fn the_walk_of_variant_paths_below_one_name_with_an_inline_target_does_not_grow_with_the_specifiers(
) {
    assert_flat_in_specifiers(Shape::InlineOneVariant, MODULES * 159);
}

#[test]
fn the_walk_of_paths_with_no_usable_prefix_stays_near_the_walk_of_paths_with_one() {
    let shared = best_with_uses(160, Shape::SubModuleVariant, 40);
    let open = best_with_uses(160, Shape::NoPrefix, 40);

    assert_eq!(shared.edges, MODULES * 160);
    assert_eq!(open.edges, MODULES * (159 + 40));
    assert!(
        open.time < shared.time * 3,
        "paths with no usable prefix took {:?}, paths with one took {:?}",
        open.time,
        shared.time
    );
}

#[test]
fn the_walk_of_unknown_names_below_a_wide_inline_module_does_not_grow_with_the_specifiers() {
    let one = best_with_uses(160, Shape::WideInline, 1);
    let many = best_with_uses(160, Shape::WideInline, 40);

    assert_eq!(one.edges, many.edges / 40);
    assert!(
        many.time < one.time * 8,
        "40 specifiers per module took {:?}, 1 specifier per module took {:?}",
        many.time,
        one.time
    );
}
