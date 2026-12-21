//! GraphReducer for Python imports.
//!
//! One Python import can run several files: the `__init__.py` of each package on the way and each
//! imported name that is a submodule. The specifier loop keeps one file for each import, so this
//! reducer resolves the Python imports and adds one edge for each file.

use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::category::{FileCategory, Language};
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::{FileId, Interner, ModuleSpecifier, RootRelativePath, Span, Vfs};
use soll_facts::python::PYTHON_OVERSIZED;
use soll_facts::types::FileFact;
use soll_parser::python::{
    is_named_test_module, PythonBound, PythonModuleMark, PythonPathAnchor, PythonPathBase,
    PythonPathKind, PythonPathRef, PythonSiteClass, PythonSiteKind, PYTHON_MAIN_MODULES,
    PYTHON_PATH_REFS, PYTHON_SCRIPT, PYTHON_SITES, PYTHON_STRING_TARGETS, PYTHON_TEST_LITERALS,
};
use soll_parser::types::ImportRecord;
use soll_resolver::python::{
    FollowedFile, FollowedImport, PythonResolution, PythonResolver, StringTargetKind,
};
use soll_resolver::python_index::{PythonModuleIndex, PythonRootGroup, PythonRootSet, PythonRoots};

use crate::reducer::cache::ReducerCache;
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

const PACKAGE_INIT: &str = "__init__.py";
const MODULE_SUFFIXES: [&str; 4] = [".py", ".pyx", ".so", ".pyd"];
const OWN_PACKAGE: &str = "__package__";
const MAIN_MODULE: &str = "__main__";
const UNRESOLVED_HELP: &str =
    "the import graph has no edge for this import, so the affected set is incomplete; \
     run the full suite, or add the module to the repository";

/// The sorted directories that a Python file reads as a whole, for example with `rglob`.
/// A directory with more files than [`DIRECTORY_EDGE_LIMIT`] gets this annotation instead of one edge for each file.
pub const PYTHON_DIRECTORY_DEPENDENCIES: AnnotationKey<Vec<String>> = AnnotationKey::new(
    "python.directory_dependencies",
    TypeTag::PythonDirectoryDependencies,
);

pub use crate::reducer::builtins::directory_limit::DIRECTORY_EDGE_LIMIT;

/// Gives the directories that a test runner puts on `sys.path` for one file. `""` is the repository root.
/// Return the same [`PythonRootGroup`] for each file that has the same directories, so no call copies them.
pub type SysPathLookup = Box<dyn Fn(&str) -> PythonRootSet>;

/// Reads the repository once and returns the [`SysPathLookup`] of its test runner.
/// The arguments are the repository root, the sorted tracked paths, the file system and the cache of the build.
/// The cache lets a later reducer of the same build reuse what the discovery read.
pub type SysPathDiscovery = fn(&Path, &[&str], &dyn Vfs, &mut ReducerCache) -> SysPathLookup;

/// Adds one edge from a Python file to each file that its imports, patch targets, bounded
/// computed imports, test literals and path references reach. Each edge has no symbols.
/// An import that points into the repository and has no module gets a diagnostic.
#[derive(Debug, Default)]
pub struct PythonReducer {
    runner_sys_path: Option<SysPathDiscovery>,
}

impl PythonReducer {
    /// Creates the reducer for a repository without a test runner.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates the reducer for a repository with a test runner.
    /// The `sys.path` directories of the runner become import roots of each file that they apply to.
    pub fn with_sys_path(discover: SysPathDiscovery) -> Self {
        Self {
            runner_sys_path: Some(discover),
        }
    }
}

impl GraphReducer for PythonReducer {
    fn name(&self) -> &str {
        "Python"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let facts = ctx.facts;
        let mut importers: Vec<&FileFact> = facts
            .iter()
            .map(|(_file_id, fact)| fact)
            .filter(|fact| fact.category == FileCategory::Source(Language::Python))
            .collect();
        if importers.is_empty() {
            return;
        }
        importers.sort_unstable_by(|left, right| left.path.as_str().cmp(right.path.as_str()));

        let file_set = ctx.file_set;
        let node_paths: Vec<String> = match file_set {
            Some(_) => Vec::new(),
            None => ctx
                .graph
                .nodes_by_path()
                .map(|node| node.path.as_str().to_owned())
                .collect(),
        };
        let tracked: Vec<&str> = match file_set {
            Some(files) => files.iter().map(String::as_str).collect(),
            None => node_paths.iter().map(String::as_str).collect(),
        };
        let (repository, root_diagnostics) = Repository::discover(
            tracked,
            &importers,
            ctx.root,
            ctx.vfs,
            ctx.reducer_cache,
            self.runner_sys_path,
        );
        for diagnostic in root_diagnostics {
            ctx.diagnostics.push(diagnostic);
        }

        let facts_by_path: FxHashMap<&str, &FileFact> = importers
            .iter()
            .map(|fact| (fact.path.as_str(), *fact))
            .collect();
        let reaches: Vec<Reach> = importers
            .iter()
            .map(|importer| repository.reach_of(importer, &facts_by_path, ctx.interner))
            .collect();
        for (importer, reach) in importers.iter().zip(reaches) {
            add_edges(ctx, importer, reach.links);
            annotate_directory_dependencies(ctx, importer, reach.directories);
            report_misses(ctx, importer.path.as_str(), &reach.misses);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Link {
    to: String,
    kind: EdgeKind,
    raw_specifier: Option<ModuleSpecifier>,
}

struct Miss {
    specifier: String,
    span: Span,
    reason: String,
}

#[derive(Clone, Copy)]
struct Origin<'s> {
    kind: EdgeKind,
    raw_specifier: Option<ModuleSpecifier>,
    reported_as: Option<(&'s str, Span)>,
}

impl Origin<'_> {
    const fn unreported(kind: EdgeKind) -> Self {
        Self {
            kind,
            raw_specifier: None,
            reported_as: None,
        }
    }
}

const BOUNDED_IMPORT: Origin<'static> = Origin::unreported(EdgeKind::Dynamic);
const REFERENCE: Origin<'static> = Origin::unreported(EdgeKind::Resolved);

#[derive(Default)]
struct Reach {
    links: Vec<Link>,
    known: FxHashSet<Link>,
    directories: BTreeSet<String>,
    misses: Vec<Miss>,
}

impl Reach {
    fn link(&mut self, to: String, origin: Origin<'_>) {
        let link = Link {
            to,
            kind: origin.kind,
            raw_specifier: origin.raw_specifier,
        };
        if self.known.insert(link.clone()) {
            self.links.push(link);
        }
    }

    fn add(&mut self, resolution: PythonResolution, origin: Origin<'_>) {
        let (reason, files, compiled) = match resolution {
            PythonResolution::Files(files) => (None, files, Vec::new()),
            PythonResolution::Compiled { paths, files } => (None, files, paths),
            PythonResolution::External { .. } => return,
            PythonResolution::Unresolved {
                reason,
                files,
                compiled,
            } => (Some(reason), files, compiled),
        };
        for file in files.into_iter().chain(compiled) {
            self.link(file, origin);
        }
        if let (Some(reason), Some((specifier, span))) = (reason, origin.reported_as) {
            self.misses.push(Miss {
                specifier: specifier.to_string(),
                span,
                reason: reason.to_string(),
            });
        }
    }
}

struct Importer<'r> {
    path: &'r str,
    roots: PythonRootSet,
    resolver: PythonResolver<'r>,
}

impl Importer<'_> {
    fn resolve_import(&self, import: &ImportRecord, interner: &Interner) -> PythonResolution {
        let specifier = import.specifier.resolve(interner);
        let is_star = import
            .namespace
            .is_some_and(|namespace| namespace.resolve(interner) == "*");
        if is_star {
            return self.resolver.resolve_star(self.path, specifier);
        }
        let names: Vec<&str> = import
            .names
            .iter()
            .map(|name| name.imported.resolve(interner))
            .collect();
        self.resolver.resolve(self.path, specifier, &names)
    }

    fn resolve_dotted_string(&self, dotted: &str) -> PythonResolution {
        self.resolver
            .resolve_string_target(self.path, dotted, StringTargetKind::Attribute)
    }
}

struct Repository<'a> {
    root: &'a Path,
    vfs: &'a dyn Vfs,
    files: TrackedFiles<'a>,
    index: PythonModuleIndex,
    roots: Rc<PythonRootGroup>,
    script_directories: FxHashSet<String>,
    runner_sys_path: Option<SysPathLookup>,
}

impl<'a> Repository<'a> {
    fn discover(
        mut tracked: Vec<&'a str>,
        importers: &[&FileFact],
        root: &'a Path,
        vfs: &'a dyn Vfs,
        cache: &mut ReducerCache,
        runner_sys_path: Option<SysPathDiscovery>,
    ) -> (Self, Vec<Diagnostic>) {
        tracked.sort_unstable();
        let discovered = PythonRoots::discover(root, &tracked, vfs, &[] as &[&str]);
        let script_directories = importers
            .iter()
            .filter(|importer| importer.annotations.get(&PYTHON_SCRIPT) == Some(true))
            .map(|importer| parent(importer.path.as_str()).to_string())
            .collect();
        let index = PythonModuleIndex::build(&tracked);
        let runner_sys_path = runner_sys_path.map(|discover| discover(root, &tracked, vfs, cache));
        let files = TrackedFiles { paths: tracked };
        let mut roots = discovered.roots;
        for directory in files.sys_path_directories(importers, &roots) {
            if !roots.contains(&directory) {
                roots.push(directory);
            }
        }
        let repository = Self {
            root,
            vfs,
            files,
            index,
            roots: Rc::new(PythonRootGroup::new(roots)),
            script_directories,
            runner_sys_path,
        };
        (repository, discovered.diagnostics)
    }

    fn reach_of(
        &self,
        fact: &FileFact,
        facts_by_path: &FxHashMap<&str, &FileFact>,
        interner: &Interner,
    ) -> Reach {
        let path = fact.path.as_str();
        let roots = self.roots_of(path);
        let import_records = |followed: &str| {
            let followed_fact = facts_by_path.get(followed)?;
            Some(followed_file(followed_fact, interner))
        };
        let importer = Importer {
            path,
            roots: roots.clone(),
            resolver: PythonResolver::new(&self.index, roots.clone())
                .reading_files(self.root, self.vfs)
                .with_import_records(&import_records),
        };
        let mut reach = Reach::default();

        let main_modules = fact
            .annotations
            .get(&PYTHON_MAIN_MODULES)
            .unwrap_or_default();
        for import in fact
            .parsed
            .imports
            .iter()
            .filter(|import| !import.is_type_only)
        {
            let specifier = import.specifier.resolve(interner);
            let origin = Origin {
                kind: if import.is_dynamic {
                    EdgeKind::Dynamic
                } else {
                    EdgeKind::Resolved
                },
                raw_specifier: Some(import.specifier),
                reported_as: Some((specifier, import.span)),
            };
            let resolution = if runs_as_main_module(&main_modules, specifier, import.span) {
                importer.resolver.resolve_main_module(path, specifier)
            } else {
                importer.resolve_import(import, interner)
            };
            reach.add(resolution, origin);
        }

        let string_targets = fact
            .annotations
            .get(&PYTHON_STRING_TARGETS)
            .unwrap_or_default();
        for target in &string_targets {
            let span = Span {
                start: target.start,
                end: target.end,
            };
            let origin = Origin {
                reported_as: Some((&target.target, span)),
                ..Origin::unreported(EdgeKind::Resolved)
            };
            reach.add(importer.resolve_dotted_string(&target.target), origin);
        }

        let sites = fact.annotations.get(&PYTHON_SITES).unwrap_or_default();
        for site in &sites {
            match &site.class {
                Some(PythonSiteClass::Bounded(bound)) => {
                    self.add_bounded_modules(&mut reach, &importer, bound);
                }
                Some(PythonSiteClass::Param {
                    prefix: Some(prefix),
                    ..
                }) if matches!(
                    site.kind,
                    PythonSiteKind::ReaderUnresolved | PythonSiteKind::SubprocessUnresolved
                ) =>
                {
                    self.add_parameter_prefix_directories(&mut reach, path, prefix, &roots);
                }
                _ => {}
            }
        }

        let references = fact.annotations.get(&PYTHON_PATH_REFS).unwrap_or_default();
        for reference in references
            .iter()
            .filter(|reference| reference.kind != PythonPathKind::SysPathInsert)
        {
            for referenced in
                self.files
                    .referenced_paths(path, &reference.anchor, &reference.path, roots.iter())
            {
                self.link_files_at(&mut reach, &referenced);
            }
        }

        let literals = if is_named_test_module(path) {
            fact.annotations
                .get(&PYTHON_TEST_LITERALS)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for literal in &literals {
            self.add_test_literal(&mut reach, &importer, &literal.value);
        }

        reach.links.retain(|link| link.to != path);
        reach
    }

    fn add_test_literal(&self, reach: &mut Reach, importer: &Importer<'_>, literal: &str) {
        if !literal.contains('/') {
            reach.add(importer.resolve_dotted_string(literal), REFERENCE);
        }
        for directory in ancestors(parent(importer.path)) {
            if let Some(referenced) = join(directory, literal) {
                self.link_files_at(reach, &referenced);
            }
        }
    }

    fn add_parameter_prefix_directories(
        &self,
        reach: &mut Reach,
        importer: &str,
        prefix: &PythonPathBase,
        roots: &PythonRootSet,
    ) {
        for directory in
            self.files
                .referenced_paths(importer, &prefix.anchor, &prefix.path, roots.iter())
        {
            if !self.files.has_file(&directory) && !self.files.files_below(&directory).is_empty() {
                reach.directories.insert(directory);
            }
        }
    }

    fn link_files_at(&self, reach: &mut Reach, path: &str) {
        let files = self.files.files_at(path);
        if files.len() > DIRECTORY_EDGE_LIMIT {
            reach.directories.insert(path.to_string());
            return;
        }
        for file in files {
            reach.link(file.to_string(), REFERENCE);
        }
    }

    fn roots_of(&self, importer: &str) -> PythonRootSet {
        let script_directories: Vec<String> = ancestors(parent(importer))
            .filter(|directory| self.script_directories.contains(*directory))
            .map(str::to_string)
            .collect();
        let mut groups = vec![Rc::clone(&self.roots)];
        if !script_directories.is_empty() {
            groups.push(Rc::new(PythonRootGroup::new(script_directories)));
        }
        if let Some(sys_path_of) = &self.runner_sys_path {
            groups.extend(sys_path_of(importer).into_groups());
        }
        PythonRootSet::new(groups)
    }

    fn add_bounded_modules(&self, reach: &mut Reach, importer: &Importer<'_>, bound: &PythonBound) {
        match bound {
            PythonBound::Table(entries) => {
                for entry in entries {
                    reach.add(importer.resolve_dotted_string(entry), BOUNDED_IMPORT);
                }
            }
            PythonBound::Prefix(prefix) => self.add_modules_with_prefix(reach, importer, prefix),
            PythonBound::Anchor(anchor) if anchor == OWN_PACKAGE => {
                self.add_own_package_modules(reach, importer)
            }
            PythonBound::Anchor(anchor) => {
                let top_level = anchor.split('.').next().unwrap_or(anchor);
                self.add_modules_with_prefix(reach, importer, &format!("{top_level}."))
            }
        }
    }

    fn add_modules_with_prefix(&self, reach: &mut Reach, importer: &Importer<'_>, prefix: &str) {
        for module in self.modules_with_prefix(&importer.roots, prefix) {
            let resolution = importer.resolver.resolve(importer.path, &module, &[]);
            reach.add(resolution, BOUNDED_IMPORT);
        }
    }

    fn add_own_package_modules(&self, reach: &mut Reach, importer: &Importer<'_>) {
        let regular_packages: Vec<&str> = ancestors(parent(importer.path))
            .take_while(|directory| !directory.is_empty())
            .take_while(|directory| self.files.has_file(&format!("{directory}/{PACKAGE_INIT}")))
            .collect();
        let Some(top_level) = regular_packages.last() else {
            let namespace_packages: Vec<&str> = importer
                .roots
                .iter()
                .filter_map(|root| path_below(importer.path, root)?.split_once('/'))
                .map(|(package, _rest)| package)
                .collect();
            for package in namespace_packages {
                self.add_modules_with_prefix(reach, importer, &format!("{package}."));
            }
            return;
        };
        let own_inits: Vec<String> = regular_packages
            .iter()
            .map(|package| format!("{package}/{PACKAGE_INIT}"))
            .collect();
        for file in self.files.files_below(top_level) {
            if is_module_file(file) && !own_inits.iter().any(|init| init == file) {
                reach.link(file.to_string(), BOUNDED_IMPORT);
            }
        }
    }

    fn modules_with_prefix(&self, roots: &PythonRootSet, prefix: &str) -> BTreeSet<String> {
        let path_prefix = prefix.replace('.', "/");
        let mut modules = BTreeSet::new();
        for root in roots.iter() {
            let start = if root.is_empty() {
                path_prefix.clone()
            } else {
                format!("{root}/{path_prefix}")
            };
            modules.extend(
                self.files
                    .files_starting_with(&start)
                    .iter()
                    .filter(|file| is_module_file(file))
                    .filter_map(|file| module_name(path_below(file, root)?)),
            );
        }
        modules
    }
}

struct TrackedFiles<'a> {
    paths: Vec<&'a str>,
}

impl<'a> TrackedFiles<'a> {
    fn sys_path_directories(&self, importers: &[&FileFact], roots: &[String]) -> Vec<String> {
        let mut directories = Vec::new();
        for importer in importers {
            let references = importer
                .annotations
                .get(&PYTHON_PATH_REFS)
                .unwrap_or_default();
            for reference in references
                .iter()
                .filter(|reference| reference.kind == PythonPathKind::SysPathInsert)
            {
                let paths = self.referenced_paths(
                    importer.path.as_str(),
                    &reference.anchor,
                    &reference.path,
                    roots.iter().map(String::as_str),
                );
                directories.extend(
                    paths
                        .into_iter()
                        .filter(|path| !self.files_below(path).is_empty()),
                );
            }
        }
        directories
    }

    fn referenced_paths<'r>(
        &self,
        importer: &str,
        anchor: &PythonPathAnchor,
        relative: &str,
        roots: impl IntoIterator<Item = &'r str>,
    ) -> Vec<String> {
        let bases: Vec<String> = match anchor {
            PythonPathAnchor::FileDir => vec![parent(importer).to_string()],
            PythonPathAnchor::Cwd => ancestors(parent(importer)).map(str::to_string).collect(),
            PythonPathAnchor::ModuleFile(module) | PythonPathAnchor::ImportedNameFile(module) => {
                self.module_files(importer, module, roots)
            }
        };
        bases
            .iter()
            .filter_map(|base| join(base, relative))
            .collect()
    }

    fn module_files<'r>(
        &self,
        importer: &str,
        module: &str,
        roots: impl IntoIterator<Item = &'r str>,
    ) -> Vec<String> {
        let name = module.trim_start_matches('.');
        let level = module.len() - name.len();
        let bases: Vec<&str> = match level {
            0 => roots.into_iter().collect(),
            _ => ancestors(parent(importer))
                .nth(level - 1)
                .into_iter()
                .collect(),
        };
        let module_path = name.replace('.', "/");
        let candidates = if module_path.is_empty() {
            vec![PACKAGE_INIT.to_string()]
        } else {
            vec![
                format!("{module_path}.py"),
                format!("{module_path}/{PACKAGE_INIT}"),
            ]
        };
        bases
            .iter()
            .flat_map(|base| candidates.iter().filter_map(|file| join(base, file)))
            .filter(|file| self.has_file(file))
            .collect()
    }

    fn has_file(&self, path: &str) -> bool {
        self.paths.binary_search(&path).is_ok()
    }

    fn files_at(&self, path: &str) -> &[&'a str] {
        match self.paths.binary_search(&path) {
            Ok(position) => &self.paths[position..=position],
            Err(_) => self.files_below(path),
        }
    }

    fn files_below(&self, directory: &str) -> &[&'a str] {
        if directory.is_empty() {
            &self.paths
        } else {
            self.files_starting_with(&format!("{directory}/"))
        }
    }

    fn files_starting_with(&self, prefix: &str) -> &[&'a str] {
        let start = self.paths.partition_point(|path| *path < prefix);
        let count = self.paths[start..].partition_point(|path| path.starts_with(prefix));
        &self.paths[start..start + count]
    }
}

fn add_edges(ctx: &mut ReducerContext<'_>, importer: &FileFact, links: Vec<Link>) {
    for link in links {
        let to = FileId::new(ctx.interner.intern(&link.to));
        if ctx.graph.node(to).is_none() {
            ctx.graph.add_node(FileNode {
                file_id: to,
                path: RootRelativePath::new(link.to),
                annotations: Annotations::new(),
            });
        }
        ctx.graph.add_edge(FileEdge {
            from: importer.file_id,
            to,
            kind: link.kind,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: link.raw_specifier,
        });
    }
}

fn annotate_directory_dependencies(
    ctx: &mut ReducerContext<'_>,
    importer: &FileFact,
    directories: BTreeSet<String>,
) {
    if directories.is_empty() {
        return;
    }
    if let Some(node) = ctx.graph.node_mut(importer.file_id) {
        let directories: Vec<String> = directories.into_iter().collect();
        node.annotations
            .set(&PYTHON_DIRECTORY_DEPENDENCIES, &directories);
    }
}

fn report_misses(ctx: &mut ReducerContext<'_>, importer: &str, misses: &[Miss]) {
    if misses.is_empty() {
        return;
    }
    let source = ctx.vfs.read_to_string(&ctx.root.join(importer)).ok();
    for miss in misses {
        let diagnostic = Diagnostic::new(
            ErrorCode::UnresolvedImport,
            format!(
                "cannot resolve '{}' from '{importer}': {}",
                miss.specifier, miss.reason
            ),
        )
        .with_file(importer)
        .with_span(miss.span)
        .with_help(UNRESOLVED_HELP);
        ctx.diagnostics.push(match &source {
            Some(source) => diagnostic.with_location(miss.span.start_line_column(source)),
            None => diagnostic,
        });
    }
}

fn runs_as_main_module(main_modules: &[PythonModuleMark], specifier: &str, span: Span) -> bool {
    main_modules
        .iter()
        .any(|mark| mark.module == specifier && mark.start == span.start && mark.end == span.end)
}

/// Gives the import records of a Python file to the extension check of [`PythonResolver`].
///
/// Only a complete parse of a `.py` file that loads files only from its own directory can be
/// "cannot extend". Each other fact is opaque, so the resolver counts the file as "can extend".
pub fn followed_file(fact: &FileFact, interner: &Interner) -> FollowedFile {
    let path = fact.path.as_str();
    let main_modules = fact
        .annotations
        .get(&PYTHON_MAIN_MODULES)
        .unwrap_or_default();
    let runtime_imports: Vec<&ImportRecord> = fact
        .parsed
        .imports
        .iter()
        .filter(|import| !import.is_type_only)
        .collect();
    let has_a_star_import = runtime_imports
        .iter()
        .any(|import| is_star_import(import, interner));
    let imports = runtime_imports
        .into_iter()
        .map(|import| {
            let specifier = import.specifier.resolve(interner);
            let module = specifier.trim_start_matches('.');
            let names = if runs_as_main_module(&main_modules, specifier, import.span) {
                vec![MAIN_MODULE.to_string()]
            } else {
                import
                    .names
                    .iter()
                    .map(|name| name.imported.resolve(interner).to_string())
                    .filter(|name| name != "*")
                    .collect()
            };
            FollowedImport {
                level: specifier.len() - module.len(),
                module: module.to_string(),
                names,
            }
        })
        .collect();
    let loaded_files: Vec<PythonPathRef> = fact
        .annotations
        .get(&PYTHON_PATH_REFS)
        .unwrap_or_default()
        .into_iter()
        .filter(loads_the_referenced_file)
        .collect();
    let repository_files: Vec<Option<String>> = loaded_files
        .iter()
        .map(|reference| repository_file(path, reference))
        .collect();
    FollowedFile {
        imports,
        opaque: !is_complete_python_source(fact)
            || has_a_star_import
            || repository_files.contains(&None),
        repository_files: repository_files.into_iter().flatten().collect(),
    }
}

fn is_complete_python_source(fact: &FileFact) -> bool {
    let has_an_opaque_site = fact
        .annotations
        .get(&PYTHON_SITES)
        .unwrap_or_default()
        .iter()
        .any(|site| site_can_load_code(&site.kind));
    fact.path.as_str().ends_with(".py")
        && !fact.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
        && !has_an_opaque_site
}

fn site_can_load_code(kind: &PythonSiteKind) -> bool {
    match kind {
        PythonSiteKind::ComputedImport
        | PythonSiteKind::ComputedTarget
        | PythonSiteKind::ComputedPath
        | PythonSiteKind::ExecOrEval
        | PythonSiteKind::ModuleScan
        | PythonSiteKind::SysPathEdit
        | PythonSiteKind::SysModulesWrite
        | PythonSiteKind::ReaderUnresolved
        | PythonSiteKind::SubprocessUnresolved
        | PythonSiteKind::ComputedMainModule => true,
    }
}

fn is_star_import(import: &ImportRecord, interner: &Interner) -> bool {
    import
        .namespace
        .is_some_and(|namespace| namespace.resolve(interner) == "*")
}

fn repository_file(importer: &str, reference: &PythonPathRef) -> Option<String> {
    match reference.anchor {
        PythonPathAnchor::FileDir => join(parent(importer), &reference.path),
        _ => None,
    }
}

fn loads_the_referenced_file(reference: &PythonPathRef) -> bool {
    matches!(
        reference.kind,
        PythonPathKind::Runpy | PythonPathKind::FileRead | PythonPathKind::SpecFromFileLocation
    )
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _name)| parent)
}

fn ancestors(directory: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(directory), |&directory| {
        (!directory.is_empty()).then(|| parent(directory))
    })
}

fn path_below<'p>(path: &'p str, root: &str) -> Option<&'p str> {
    if root.is_empty() {
        Some(path)
    } else {
        path.strip_prefix(root)?.strip_prefix('/')
    }
}

fn join(base: &str, relative: &str) -> Option<String> {
    let mut segments: Vec<&str> = base
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(segments.join("/"))
}

fn is_module_file(path: &str) -> bool {
    MODULE_SUFFIXES.iter().any(|suffix| path.ends_with(suffix))
}

fn module_name(path_below_root: &str) -> Option<String> {
    let (directory, file_name) = path_below_root
        .rsplit_once('/')
        .unwrap_or(("", path_below_root));
    let stem = file_name
        .split('.')
        .next()
        .filter(|stem| *stem != "__init__");
    let segments: Vec<&str> = directory
        .split('/')
        .filter(|segment| !segment.is_empty())
        .chain(stem)
        .collect();
    (!segments.is_empty()).then(|| segments.join("."))
}
