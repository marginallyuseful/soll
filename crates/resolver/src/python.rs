//! Python module resolver.
//!
//! It maps one import to the tracked files that Python runs for that import.
//! When more than one file can match, it returns each candidate.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::slice;

use icu_normalizer::ComposingNormalizerBorrowed;
use soll_core::vfs::Vfs;

use crate::python_index::{
    module_name, split_parent, ModuleCandidates, PythonModuleIndex, PythonRootSet,
};
use crate::python_startup::is_startup_module;

const PACKAGE_INIT: &str = "__init__";
const MAIN_MODULE: &str = "__main__";
const PATH_EXTENSIONS: [&str; 4] = [
    "__path__",
    "extend_path",
    "declare_namespace",
    "submodule_search_locations",
];
const IMPORT_DEPTH_LIMIT: usize = 4;

/// The result of one Python import.
///
/// Each list is sorted. A list has no importer and no `__init__` of the package chain of the
/// importer, because Python ran those files before the importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PythonResolution {
    /// The tracked `.py` files that Python runs, with the `__init__.py` of each package on the way.
    Files(Vec<String>),
    /// A compiled module can win at run time. `paths` has each compiled candidate.
    /// `files` has the `.py` files that Python also runs or can run in its place.
    Compiled {
        paths: Vec<String>,
        files: Vec<String>,
    },
    /// No root has code for the top-level name, so an installed package supplies it.
    /// A package or module of that name in a directory that is not a root gives `Unresolved`.
    /// A startup name, or only the importer and the `__init__` of its packages, stays `External`.
    External { top_level: String },
    /// The import points into the repository, but no tracked module matches.
    /// `files` has the `.py` files that Python runs before the import fails.
    /// `compiled` has the compiled candidates that Python can run before the import fails.
    Unresolved {
        reason: UnresolvedReason,
        files: Vec<String>,
        compiled: Vec<String>,
    },
}

/// Why an import that points into the repository has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedReason {
    /// `module` is the first dotted name that has no tracked file or directory.
    MissingModule { module: String },
    /// The dotted name has no module part, as in `:C` or in an empty string.
    EmptyModuleName,
    /// The dots of a relative import go above each root that contains the importer.
    BeyondTopLevelPackage,
    /// No root has code for the top-level name, but a directory that is not a root has a package
    /// or module with that name. A setting that soll does not read can put that directory on
    /// `sys.path`.
    PackageOutsideRoots,
}

impl fmt::Display for UnresolvedReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModule { module } => {
                write!(formatter, "the repository has no module `{module}`")
            }
            Self::EmptyModuleName => formatter.write_str("the module name is empty"),
            Self::BeyondTopLevelPackage => {
                formatter.write_str("the relative import goes above the top-level package")
            }
            Self::PackageOutsideRoots => formatter.write_str(
                "the repository has a package or module with this name in a directory that is not a root",
            ),
        }
    }
}

/// What a dotted string names.
///
/// Each name of a module target is a module. The tail of an attribute target is attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringTargetKind {
    /// A module, as in `importlib.import_module` and `__import__`.
    Module,
    /// A module and then attributes, as in `mock.patch`.
    Attribute,
}

/// Resolves Python imports against a [`PythonModuleIndex`] and a list of roots.
///
/// A missed file is a missed test, so the resolver searches each root and keeps each match.
/// It also searches each ancestor directory of the importer that is not a root.
/// The working directory of a test run is such a directory, and soll cannot see it.
pub struct PythonResolver<'a> {
    index: &'a PythonModuleIndex,
    roots: PythonRootSet,
    files: Option<RepositoryFiles<'a>>,
    import_records: Option<ImportRecordProvider<'a>>,
    extending_packages: RefCell<HashMap<String, bool>>,
    sources: RefCell<HashMap<String, Option<SourceFacts>>>,
}

/// The module reference of one static or literal dynamic import in a followed file.
///
/// `level` is the count of leading dots. `names` are the names of a from-import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedImport {
    pub level: usize,
    pub module: String,
    pub names: Vec<String>,
}

/// The import records of one repository file that the extension check follows.
///
/// `repository_files` are the repository-relative files that `runpy` or `exec` runs.
/// `opaque` is true when soll cannot evaluate the file, so the file can extend `__path__`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedFile {
    pub imports: Vec<FollowedImport>,
    pub repository_files: Vec<String>,
    pub opaque: bool,
}

/// Gives the [`FollowedFile`] of a repository-relative path, or `None` when the caller has no record.
pub type ImportRecordProvider<'a> = &'a dyn Fn(&str) -> Option<FollowedFile>;

#[derive(Clone)]
struct SourceFacts {
    mentions_a_path_extension: bool,
    followed: FollowedFile,
}

#[derive(Clone, Copy)]
struct RepositoryFiles<'a> {
    root: &'a Path,
    vfs: &'a dyn Vfs,
}

impl<'a> PythonResolver<'a> {
    /// Creates a resolver. `roots` are root-relative directories. `""` is the repository root.
    ///
    /// Python puts the directory of a script first on `sys.path`. For a script, the caller adds
    /// that directory to `roots`.
    pub fn new(index: &'a PythonModuleIndex, roots: impl Into<PythonRootSet>) -> Self {
        Self {
            index,
            roots: roots.into(),
            files: None,
            import_records: None,
            extending_packages: RefCell::default(),
            sources: RefCell::default(),
        }
    }

    /// Lets the resolver read the `__init__.py` of a package in a directory that is not a root.
    ///
    /// Without files, the resolver counts each such package as one that can extend `__path__`.
    pub fn reading_files(self, root: &'a Path, vfs: &'a dyn Vfs) -> Self {
        Self {
            files: Some(RepositoryFiles { root, vfs }),
            ..self
        }
    }

    /// Lets the resolver follow the imports of a package `__init__.py` outside the roots.
    ///
    /// Without a provider, each such package can extend `__path__`. The resolver has no parser.
    pub fn with_import_records(self, provider: ImportRecordProvider<'a>) -> Self {
        Self {
            import_records: Some(provider),
            ..self
        }
    }

    fn with_roots(&self, roots: &[String]) -> PythonResolver<'a> {
        PythonResolver {
            index: self.index,
            roots: roots.into(),
            files: self.files,
            import_records: self.import_records,
            extending_packages: RefCell::default(),
            sources: RefCell::default(),
        }
    }

    /// Resolves an import statement in `importer`, with NFKC applied to the names as Python does.
    ///
    /// `specifier` is the dotted module path with its leading dots. `names` are the names after
    /// `import` in a `from` import. A name that is a submodule adds the file of that submodule.
    /// A namespace package has no attributes, so a name that is not a submodule is a miss.
    pub fn resolve(&self, importer: &str, specifier: &str, names: &[&str]) -> PythonResolution {
        let names: Vec<Cow<'_, str>> = names.iter().map(|name| nfkc(name)).collect();
        let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
        let specifier = nfkc(specifier);
        let resolve_in = |resolver: &PythonResolver<'_>, specifier: &str| {
            resolver.resolve_exact(importer, specifier, &names)
        };
        let outcome = self.or_outside_roots(importer, &specifier, |resolver| {
            resolve_in(resolver, &specifier)
        });
        self.or_absolute_names(importer, &specifier, &names, outcome, resolve_in)
    }

    fn resolve_exact(&self, importer: &str, specifier: &str, names: &[&str]) -> Outcome {
        let mut search = match self.search_module(importer, specifier, names) {
            Ok(search) => search,
            Err(outcome) => return outcome,
        };
        let target_has_code = search.target_has_code;
        let probed: Vec<(&str, Option<bool>)> = names
            .iter()
            .map(|name| (*name, search.probe(name).map(|module| module.has_code)))
            .collect();
        let first_missing = probed.iter().find(|(_, has_code)| has_code.is_none());
        match first_missing {
            Some((name, _)) if !target_has_code => search.miss(
                importer,
                || qualify(specifier, name),
                top_level_name(specifier),
            ),
            _ => {
                search.portion_modules.extend(
                    probed
                        .iter()
                        .filter(|(_, has_code)| *has_code != Some(true))
                        .map(|(name, _)| qualify(specifier, name)),
                );
                search.finish(importer, top_level_name(specifier))
            }
        }
    }

    /// Resolves `from <specifier> import *` in `importer`, with NFKC applied to the specifier.
    ///
    /// `__all__` of a package can name each of its submodules, and soll does not read `__all__`.
    /// So the result also has each direct submodule of the package.
    pub fn resolve_star(&self, importer: &str, specifier: &str) -> PythonResolution {
        let specifier = nfkc(specifier);
        let resolve_in = |resolver: &PythonResolver<'_>, specifier: &str| {
            resolver.resolve_star_exact(importer, specifier)
        };
        let outcome = self.or_outside_roots(importer, &specifier, |resolver| {
            resolve_in(resolver, &specifier)
        });
        self.or_absolute_names(importer, &specifier, &[], outcome, resolve_in)
    }

    fn resolve_star_exact(&self, importer: &str, specifier: &str) -> Outcome {
        let mut search = match self.search_module(importer, specifier, &[]) {
            Ok(search) => search,
            Err(outcome) => return outcome,
        };
        if search.target_has_code {
            if search.has_packages() {
                search.portion_modules.push(specifier.to_string());
            }
            search.add_each_submodule();
        }
        search.finish(importer, top_level_name(specifier))
    }

    fn search_module<'s>(
        &'s self,
        importer: &'s str,
        specifier: &'s str,
        names: &'s [&'s str],
    ) -> Result<Search<'s>, Outcome> {
        if specifier.is_empty() {
            return Err(
                unresolved(UnresolvedReason::EmptyModuleName, Vec::new(), Vec::new()).into(),
            );
        }
        let module_path = specifier.trim_start_matches('.');
        let level = specifier.len() - module_path.len();
        let mut search = if level == 0 {
            Search::from_roots(self.index, &self.roots, specifier, names)
        } else {
            match self.relative_packages(importer, level) {
                Some(packages) => {
                    Search::from_packages(self.index, &self.roots, specifier, names, packages)
                }
                None => {
                    return Err(unresolved(
                        UnresolvedReason::BeyondTopLevelPackage,
                        Vec::new(),
                        Vec::new(),
                    )
                    .into())
                }
            }
        };

        let segments: Vec<&str> = match module_path {
            "" => Vec::new(),
            path => path.split('.').collect(),
        };
        let matched = search.descend_each(&segments);
        if matched < segments.len() {
            let module = || dotted_prefix(specifier, matched + 1).to_string();
            return Err(search.miss(importer, module, top_level_name(specifier)));
        }
        Ok(search)
    }

    /// Resolves a dotted string such as the target of `mock.patch` or `importlib.import_module`.
    ///
    /// A module target resolves like an `import` statement, and a leading dot makes it relative.
    /// An attribute target adds each prefix that is a module. The names after it are attributes.
    /// The part before a colon is the module. A string is not normalized with NFKC.
    pub fn resolve_string_target(
        &self,
        importer: &str,
        dotted: &str,
        kind: StringTargetKind,
    ) -> PythonResolution {
        let module = dotted.split_once(':').map_or(dotted, |(module, _)| module);
        let resolve_in = |resolver: &PythonResolver<'_>, target: &str| match kind {
            StringTargetKind::Module => resolver.resolve_exact(importer, target, &[]),
            StringTargetKind::Attribute => resolver.resolve_attribute_target(importer, target),
        };
        let outcome =
            self.or_outside_roots(importer, module, |resolver| resolve_in(resolver, dotted));
        self.or_absolute_names(importer, dotted, &[], outcome, resolve_in)
    }

    /// Resolves the target of `python -m <dotted>` or `runpy.run_module(<dotted>)`.
    ///
    /// Both run the `__main__` module of a package, and an import does not.
    pub fn resolve_main_module(&self, importer: &str, dotted: &str) -> PythonResolution {
        self.or_outside_roots(importer, dotted, |resolver| {
            resolver.resolve_main_module_exact(importer, dotted)
        })
        .resolution
    }

    fn resolve_main_module_exact(&self, importer: &str, dotted: &str) -> Outcome {
        let mut search = match self.search_module(importer, dotted, &[]) {
            Ok(search) => search,
            Err(outcome) => return outcome,
        };
        if search.probe(MAIN_MODULE).is_none() && search.has_packages() {
            search.portion_modules.push(qualify(dotted, MAIN_MODULE));
        }
        search.finish(importer, top_level_name(dotted))
    }

    fn resolve_attribute_target(&self, importer: &str, dotted: &str) -> Outcome {
        if dotted.is_empty() || dotted.starts_with('.') {
            return self.resolve_exact(importer, dotted, &[]);
        }
        if let Some((module, _attributes)) = dotted.split_once(':') {
            return self.resolve_exact(importer, module, &[]);
        }
        let segments: Vec<&str> = dotted.split('.').collect();
        let top_level = segments[0];
        let mut search = Search::from_roots(self.index, &self.roots, dotted, &[]);
        let matched = search.descend_each(&segments);
        if matched < segments.len() {
            let module = || dotted_prefix(dotted, matched + 1).to_string();
            if !search.target_has_code {
                return search.miss(importer, module, top_level);
            }
            search.portion_modules.push(module());
        }
        search.finish(importer, top_level)
    }

    fn or_outside_roots(
        &self,
        importer: &str,
        module: &str,
        resolve: impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> Outcome {
        let outcome = resolve(self);
        let Some(top_level) = absolute_top_level(module).filter(|name| !is_startup_module(name))
        else {
            return outcome;
        };
        let candidates: Vec<PythonResolution> = self
            .ancestor_candidates(importer, top_level, &resolve)
            .into_iter()
            .chain(self.resolve_anywhere(top_level, &outcome.portion_modules, &resolve))
            .collect();
        if candidates.is_empty() {
            return outcome;
        }
        merge_candidates(outcome.resolution, candidates).into()
    }

    fn or_absolute_names(
        &self,
        importer: &str,
        specifier: &str,
        names: &[&str],
        outcome: Outcome,
        resolve: impl Fn(&PythonResolver<'_>, &str) -> Outcome,
    ) -> PythonResolution {
        let Outcome {
            resolution,
            portion_modules,
        } = outcome;
        if !specifier.starts_with('.') {
            return resolution;
        }
        let candidates: Vec<PythonResolution> = entry_packages(importer, specifier)
            .into_iter()
            .flat_map(|(directory, package)| {
                let absolute = absolute_name(&package, specifier);
                let entry = Entry {
                    directory,
                    required: portion_modules
                        .iter()
                        .map(|module| absolute_name(&package, module))
                        .collect(),
                    specifier,
                    names,
                    package,
                    absolute,
                };
                self.candidates_of_entry(importer, &entry, &resolve)
            })
            .filter(|candidate| !matches!(candidate, PythonResolution::External { .. }))
            .collect();
        if candidates.is_empty() {
            return resolution;
        }
        merge_candidates(resolution, candidates)
    }

    fn candidates_of_entry(
        &self,
        importer: &str,
        entry: &Entry<'_>,
        resolve: &impl Fn(&PythonResolver<'_>, &str) -> Outcome,
    ) -> Vec<PythonResolution> {
        let absolute = entry.absolute.as_str();
        let top_level = top_level_name(absolute);
        if is_startup_module(top_level) {
            return Vec::new();
        }
        let resolve_absolute = |resolver: &PythonResolver<'_>| resolve(resolver, absolute);
        let roots_have_top_level = self.roots_have(top_level);
        let mut candidates = if self.is_root(entry.directory) {
            self.ancestor_candidates(importer, top_level, &resolve_absolute)
        } else if roots_have_top_level {
            vec![
                self.or_outside_roots(importer, absolute, resolve_absolute)
                    .resolution,
            ]
        } else {
            Vec::new()
        };
        let mut directories = self.directories_outside_roots_with(top_level, &entry.required);
        if !roots_have_top_level {
            let extending = self.directories_that_extend_the_path(top_level, entry, &directories);
            directories.extend(extending);
            directories.sort_unstable();
            directories.dedup();
        }
        candidates.extend(self.resolve_in_directories(&directories, resolve_absolute));
        candidates
    }

    fn ancestor_candidates(
        &self,
        importer: &str,
        top_level: &str,
        resolve: &impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> Vec<PythonResolution> {
        self.ancestor_directories_with(importer, top_level)
            .iter()
            .map(|directory| resolve(&self.with_roots(slice::from_ref(directory))).resolution)
            .filter(|candidate| !matches!(candidate, PythonResolution::External { .. }))
            .collect()
    }

    fn directories_that_extend_the_path(
        &self,
        top_level: &str,
        entry: &Entry<'_>,
        known: &[String],
    ) -> Vec<String> {
        if !self.package_can_extend(top_level, &entry.package) {
            return Vec::new();
        }
        let targets = target_modules(&entry.absolute, entry.specifier, entry.names);
        self.index
            .directories_with(top_level)
            .filter(|directory| !self.is_root(directory))
            .filter(|directory| *directory != entry.directory)
            .filter(|directory| !known.iter().any(|known| known == directory))
            .filter(|directory| {
                targets
                    .iter()
                    .any(|module| has_module(self.index, directory, module))
            })
            .map(str::to_string)
            .collect()
    }

    fn package_can_extend(&self, top_level: &str, package: &str) -> bool {
        if let Some(can_extend) = self.extending_packages.borrow().get(package) {
            return *can_extend;
        }
        let can_extend = self
            .index
            .directories_with(top_level)
            .filter(|directory| !self.is_root(directory))
            .any(|directory| {
                package_inits(self.index, directory, package)
                    .into_iter()
                    .any(|init| self.module_can_extend(init))
            });
        self.extending_packages
            .borrow_mut()
            .insert(package.to_string(), can_extend);
        can_extend
    }

    fn module_can_extend(&self, module: &ModuleCandidates) -> bool {
        let (Some(files), Some(provider), Some(source), true) = (
            self.files,
            self.import_records,
            module.source.as_deref(),
            module.compiled.is_empty(),
        ) else {
            return true;
        };
        let mut visited: HashSet<String> = HashSet::from([source.to_string()]);
        let mut layer = vec![source.to_string()];
        for depth in 0..=IMPORT_DEPTH_LIMIT {
            let mut next = Vec::new();
            for path in &layer {
                let Some(facts) = self.source_facts(files, provider, path) else {
                    return true;
                };
                if facts.mentions_a_path_extension || facts.followed.opaque {
                    return true;
                }
                if depth == IMPORT_DEPTH_LIMIT {
                    continue;
                }
                for file in &facts.followed.repository_files {
                    if visited.insert(file.clone()) {
                        next.push(file.clone());
                    }
                }
                for imported in self.imported_modules(path, &facts.followed.imports) {
                    if imported.source.is_none() || !imported.compiled.is_empty() {
                        return true;
                    }
                    let imported = imported.source.as_deref().unwrap_or_default();
                    if visited.insert(imported.to_string()) {
                        next.push(imported.to_string());
                    }
                }
            }
            layer = next;
        }
        false
    }

    fn source_facts(
        &self,
        files: RepositoryFiles<'_>,
        provider: ImportRecordProvider<'_>,
        path: &str,
    ) -> Option<SourceFacts> {
        if let Some(facts) = self.sources.borrow().get(path) {
            return facts.clone();
        }
        let text = files.vfs.read_to_string(&files.root.join(path)).ok();
        let facts = text
            .zip(provider(path))
            .map(|(text, followed)| SourceFacts {
                mentions_a_path_extension: PATH_EXTENSIONS.iter().any(|name| text.contains(name)),
                followed,
            });
        self.sources
            .borrow_mut()
            .insert(path.to_string(), facts.clone());
        facts
    }

    fn imported_modules(
        &self,
        importer: &str,
        imports: &[FollowedImport],
    ) -> Vec<&'a ModuleCandidates> {
        let package = split_parent(importer).0;
        imports
            .iter()
            .flat_map(|statement| statement.modules())
            .flat_map(|(level, module)| self.modules_named(package, level, &module))
            .collect()
    }

    fn modules_named(
        &self,
        package: &str,
        level: usize,
        module: &str,
    ) -> Vec<&'a ModuleCandidates> {
        let bases: Vec<&str> = if level == 0 {
            self.index
                .directories_with(top_level_name(module))
                .collect()
        } else {
            relative_base_of_package(package, level)
                .into_iter()
                .collect()
        };
        bases
            .into_iter()
            .flat_map(|base| modules_on_the_way(self.index, base, module))
            .collect()
    }

    fn ancestor_directories_with(&self, importer: &str, name: &str) -> Vec<String> {
        std::iter::successors(parent_directory(importer), |&directory| {
            parent_directory(directory)
        })
        .filter(|directory| !self.is_root(directory))
        .filter(|directory| self.index.lookup(directory, name).is_some())
        .map(str::to_string)
        .collect()
    }

    fn resolve_anywhere(
        &self,
        top_level: &str,
        portion_modules: &[String],
        resolve: impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> Option<PythonResolution> {
        let roots = self.directories_outside_roots_with(top_level, portion_modules);
        self.resolve_in_directories(&roots, resolve)
    }

    fn resolve_in_directories(
        &self,
        roots: &[String],
        resolve: impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> Option<PythonResolution> {
        if roots.is_empty() {
            return None;
        }
        match resolve(&self.with_roots(roots)).resolution {
            PythonResolution::External { .. } => None,
            candidate => {
                let (files, compiled) = paths_of(&candidate);
                Some(outside_roots(files.to_vec(), compiled.to_vec()))
            }
        }
    }

    fn directories_outside_roots_with(
        &self,
        top_level: &str,
        portion_modules: &[String],
    ) -> Vec<String> {
        if portion_modules.is_empty() {
            return Vec::new();
        }
        let mut roots: Vec<String> = self
            .index
            .directories_with(top_level)
            .filter(|directory| !self.is_root(directory))
            .filter(|directory| {
                portion_modules
                    .iter()
                    .any(|module| has_module(self.index, directory, module))
            })
            .map(str::to_string)
            .collect();
        roots.sort_unstable();
        roots.dedup();
        roots
    }

    fn is_root(&self, directory: &str) -> bool {
        self.roots.contains(directory)
    }

    fn roots_have(&self, name: &str) -> bool {
        self.index
            .directories_with(name)
            .any(|directory| self.roots.contains(directory))
    }

    fn relative_packages<'s>(&'s self, importer: &'s str, level: usize) -> Option<Vec<&'s str>> {
        let base = relative_base(importer, level)?;
        let mut packages = vec![base];
        let mut is_below_a_root = false;
        for root in directories_above(base).filter(|root| self.roots.contains(root)) {
            let Some(name) = path_below(base, root) else {
                continue;
            };
            is_below_a_root = true;
            for package in directories_named(self.index, &self.roots, name) {
                if !packages.contains(&package) {
                    packages.push(package);
                }
            }
        }
        is_below_a_root.then_some(packages)
    }
}

impl FollowedImport {
    fn modules(&self) -> Vec<(usize, String)> {
        let module = (!self.module.is_empty()).then(|| self.module.clone());
        module
            .iter()
            .cloned()
            .chain(self.names.iter().map(|name| match &self.module {
                module if module.is_empty() => name.clone(),
                module => format!("{module}.{name}"),
            }))
            .map(|module| (self.level, module))
            .collect()
    }
}

fn relative_base_of_package(package: &str, level: usize) -> Option<&str> {
    (1..level).try_fold(package, |directory, _| parent_directory(directory))
}

fn modules_on_the_way<'i>(
    index: &'i PythonModuleIndex,
    base: &str,
    module: &str,
) -> Vec<&'i ModuleCandidates> {
    let mut current = base;
    let mut modules = Vec::new();
    for name in module.split('.') {
        let Some(candidates) = index.lookup(current, name) else {
            break;
        };
        if candidates.has_code() {
            modules.push(candidates);
        }
        let Some(next) = candidates.directory.as_deref() else {
            break;
        };
        current = next;
        modules.extend(index.lookup(current, PACKAGE_INIT));
    }
    modules
}

struct Entry<'i> {
    directory: &'i str,
    package: String,
    absolute: String,
    required: Vec<String>,
    specifier: &'i str,
    names: &'i [&'i str],
}

struct Outcome {
    resolution: PythonResolution,
    portion_modules: Vec<String>,
}

impl From<PythonResolution> for Outcome {
    fn from(resolution: PythonResolution) -> Self {
        Self {
            resolution,
            portion_modules: Vec::new(),
        }
    }
}

enum Packages<'s> {
    Roots,
    Listed(Vec<&'s str>),
}

struct Search<'s> {
    index: &'s PythonModuleIndex,
    roots: &'s PythonRootSet,
    specifier: &'s str,
    names: &'s [&'s str],
    packages: Packages<'s>,
    files: BTreeSet<&'s str>,
    compiled: BTreeSet<&'s str>,
    is_first_party: bool,
    target_has_code: bool,
    portion_modules: Vec<String>,
}

#[derive(Default)]
struct Matched<'s> {
    packages: Vec<&'s str>,
    has_code: bool,
}

impl<'s> Search<'s> {
    fn from_roots(
        index: &'s PythonModuleIndex,
        roots: &'s PythonRootSet,
        specifier: &'s str,
        names: &'s [&'s str],
    ) -> Self {
        Self {
            index,
            roots,
            specifier,
            names,
            packages: Packages::Roots,
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: false,
            target_has_code: false,
            portion_modules: Vec::new(),
        }
    }

    fn from_packages(
        index: &'s PythonModuleIndex,
        roots: &'s PythonRootSet,
        specifier: &'s str,
        names: &'s [&'s str],
        packages: Vec<&'s str>,
    ) -> Self {
        let target_has_code = packages
            .iter()
            .any(|package| is_regular_package(index, package));
        let mut search = Self {
            index,
            roots,
            specifier,
            names,
            packages: Packages::Listed(packages),
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: true,
            target_has_code,
            portion_modules: Vec::new(),
        };
        if !target_has_code {
            search.portion_modules = search.first_modules(top_level_name(specifier));
        }
        search
    }

    fn first_modules(&self, top_level: &str) -> Vec<String> {
        if !self.specifier.starts_with('.') {
            return vec![top_level.to_string()];
        }
        let is_only_dots = self.specifier.trim_start_matches('.').is_empty();
        match (is_only_dots, self.names) {
            (false, _) => vec![first_module(self.specifier).to_string()],
            (true, []) => vec![self.specifier.to_string()],
            (true, names) => names
                .iter()
                .map(|name| qualify(self.specifier, name))
                .collect(),
        }
    }

    fn descend_each(&mut self, segments: &[&str]) -> usize {
        let mut matched = 0;
        while matched < segments.len() && self.descend(segments[matched]) {
            matched += 1;
            if !self.target_has_code && self.portion_modules.is_empty() {
                self.portion_modules
                    .push(dotted_prefix(self.specifier, matched).to_string());
            }
        }
        matched
    }

    fn descend(&mut self, name: &str) -> bool {
        let Some(matched) = self.probe(name) else {
            return false;
        };
        self.packages = Packages::Listed(matched.packages);
        self.target_has_code = matched.has_code;
        true
    }

    fn probe(&mut self, name: &str) -> Option<Matched<'s>> {
        let index = self.index;
        let mut matched: Option<Matched<'s>> = None;
        for package in self.packages_with(name) {
            let Some(candidates) = index.lookup(package, name) else {
                continue;
            };
            let level = matched.get_or_insert_with(Matched::default);
            let init = match candidates.directory.as_deref() {
                Some(directory) => {
                    level.packages.push(directory);
                    index.lookup(directory, PACKAGE_INIT)
                }
                None => None,
            };
            for module in [Some(candidates), init].into_iter().flatten() {
                level.has_code |= module.has_code();
                self.files.extend(module.source.as_deref());
                self.compiled
                    .extend(module.compiled.iter().map(String::as_str));
            }
        }
        self.is_first_party |= matched.as_ref().is_some_and(|level| level.has_code);
        matched
    }

    fn has_packages(&self) -> bool {
        match &self.packages {
            Packages::Roots => !self.roots.is_empty(),
            Packages::Listed(packages) => !packages.is_empty(),
        }
    }

    fn packages_with(&self, name: &str) -> Vec<&'s str> {
        match &self.packages {
            Packages::Roots => {
                let mut directories: Vec<&'s str> = self
                    .index
                    .directories_with(name)
                    .filter(|directory| self.roots.contains(directory))
                    .collect();
                directories.sort_unstable();
                directories.dedup();
                directories
            }
            Packages::Listed(packages) => packages.clone(),
        }
    }

    fn add_each_submodule(&mut self) {
        let index = self.index;
        let packages: Vec<&str> = match &self.packages {
            Packages::Roots => self.roots.iter().collect(),
            Packages::Listed(packages) => packages.clone(),
        };
        let names: Vec<&'s str> = packages
            .iter()
            .flat_map(|package| index.module_names(package))
            .filter(|name| *name != PACKAGE_INIT)
            .collect();
        for name in names {
            self.probe(name);
        }
    }

    fn miss(self, importer: &str, module: impl FnOnce() -> String, top_level: &str) -> Outcome {
        let portion_modules = self.first_modules(top_level);
        if !self.is_first_party {
            return Outcome {
                resolution: external(top_level),
                portion_modules,
            };
        }
        let importer_packages = package_chain(self.index, self.roots, importer);
        let files = after_importer(importer, &importer_packages, self.files);
        let compiled = after_importer(importer, &importer_packages, self.compiled);
        let module = module();
        Outcome {
            resolution: unresolved(UnresolvedReason::MissingModule { module }, files, compiled),
            portion_modules,
        }
    }

    fn finish(self, importer: &str, top_level: &str) -> Outcome {
        let portion_modules = self.portion_modules;
        if !self.is_first_party {
            return Outcome {
                resolution: external(top_level),
                portion_modules,
            };
        }
        let importer_packages = package_chain(self.index, self.roots, importer);
        let files = after_importer(importer, &importer_packages, self.files);
        let paths = after_importer(importer, &importer_packages, self.compiled);
        let resolution = if paths.is_empty() {
            PythonResolution::Files(files)
        } else {
            PythonResolution::Compiled { paths, files }
        };
        Outcome {
            resolution,
            portion_modules,
        }
    }
}

fn after_importer(
    importer: &str,
    importer_packages: &[&str],
    paths: BTreeSet<&str>,
) -> Vec<String> {
    paths
        .into_iter()
        .filter(|path| !runs_before(importer, importer_packages, path))
        .map(str::to_string)
        .collect()
}

fn runs_before(importer: &str, importer_packages: &[&str], path: &str) -> bool {
    let (package, file_name) = split_parent(path);
    path == importer
        || (module_name(file_name) == PACKAGE_INIT && importer_packages.contains(&package))
}

fn package_chain<'i>(
    index: &PythonModuleIndex,
    roots: &PythonRootSet,
    importer: &'i str,
) -> Vec<&'i str> {
    let Some(root) = deepest_root_containing(roots, importer) else {
        return Vec::new();
    };
    std::iter::successors(parent_directory(importer), |&directory| {
        parent_directory(directory)
    })
    .take_while(|directory| is_below(directory, root) && is_regular_package(index, directory))
    .collect()
}

fn deepest_root_containing<'p>(roots: &PythonRootSet, path: &'p str) -> Option<&'p str> {
    directories_above(path).find(|root| roots.contains(root))
}

fn directories_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(parent_directory(path), |&directory| {
        parent_directory(directory)
    })
}

fn is_regular_package(index: &PythonModuleIndex, directory: &str) -> bool {
    index
        .lookup(directory, PACKAGE_INIT)
        .is_some_and(ModuleCandidates::has_code)
}

fn path_below<'p>(path: &'p str, root: &str) -> Option<&'p str> {
    let rest = if root.is_empty() {
        path
    } else {
        path.strip_prefix(root)?.strip_prefix('/')?
    };
    (!rest.is_empty()).then_some(rest)
}

fn is_below(path: &str, root: &str) -> bool {
    path_below(path, root).is_some()
}

fn directories_named<'s>(
    index: &'s PythonModuleIndex,
    roots: &PythonRootSet,
    path: &str,
) -> Vec<&'s str> {
    let first = path.split('/').next().unwrap_or(path);
    let mut directories: Vec<&'s str> = index
        .directories_with(first)
        .filter(|directory| roots.contains(directory))
        .collect();
    directories.sort_unstable();
    directories.dedup();
    for name in path.split('/') {
        directories = directories
            .iter()
            .filter_map(|directory| index.lookup(directory, name)?.directory.as_deref())
            .collect();
    }
    directories
}

fn relative_base(importer: &str, level: usize) -> Option<&str> {
    let mut base = parent_directory(importer)?;
    for _ in 1..level {
        base = parent_directory(base)?;
    }
    Some(base)
}

fn entry_packages<'i>(importer: &'i str, specifier: &str) -> Vec<(&'i str, String)> {
    let level = specifier.len() - specifier.trim_start_matches('.').len();
    let Some(base) = relative_base(importer, level) else {
        return Vec::new();
    };
    std::iter::successors(parent_directory(base), |&directory| {
        parent_directory(directory)
    })
    .filter_map(|entry| Some((entry, path_below(base, entry)?.replace('/', "."))))
    .collect()
}

fn target_modules(absolute: &str, specifier: &str, names: &[&str]) -> Vec<String> {
    let has_module_part = !specifier.trim_start_matches('.').is_empty();
    has_module_part
        .then(|| absolute.to_string())
        .into_iter()
        .chain(names.iter().map(|name| qualify(absolute, name)))
        .collect()
}

fn package_inits<'i>(
    index: &'i PythonModuleIndex,
    directory: &str,
    package: &str,
) -> Vec<&'i ModuleCandidates> {
    let mut current = directory;
    let mut inits = Vec::new();
    for name in package.split('.') {
        let Some(next) = index
            .lookup(current, name)
            .and_then(|candidates| candidates.directory.as_deref())
        else {
            break;
        };
        current = next;
        inits.extend(index.lookup(current, PACKAGE_INIT));
    }
    inits
}

fn absolute_name(package: &str, relative: &str) -> String {
    match relative.trim_start_matches('.') {
        "" => package.to_string(),
        module_path => format!("{package}.{module_path}"),
    }
}

fn first_module(specifier: &str) -> &str {
    let dots = specifier.len() - specifier.trim_start_matches('.').len();
    let end = specifier[dots..]
        .find(['.', ':'])
        .map_or(specifier.len(), |length| dots + length);
    &specifier[..end]
}

fn dotted_prefix(specifier: &str, names: usize) -> &str {
    let dots = specifier.len() - specifier.trim_start_matches('.').len();
    let end = specifier[dots..]
        .match_indices('.')
        .nth(names.saturating_sub(1))
        .map_or(specifier.len(), |(position, _)| dots + position);
    &specifier[..end]
}

fn has_module(index: &PythonModuleIndex, directory: &str, module: &str) -> bool {
    let mut current = directory;
    let mut names = module.split('.').peekable();
    while let Some(name) = names.next() {
        let Some(candidates) = index.lookup(current, name) else {
            return false;
        };
        if names.peek().is_none() {
            return true;
        }
        let Some(next) = candidates.directory.as_deref() else {
            return false;
        };
        current = next;
    }
    false
}

fn parent_directory(path: &str) -> Option<&str> {
    (!path.is_empty()).then(|| split_parent(path).0)
}

fn nfkc(text: &str) -> Cow<'_, str> {
    ComposingNormalizerBorrowed::new_nfkc().normalize(text)
}

fn top_level_name(specifier: &str) -> &str {
    let module_path = specifier.trim_start_matches('.');
    module_path
        .split_once('.')
        .map_or(module_path, |(first, _)| first)
}

fn qualify(specifier: &str, name: &str) -> String {
    if specifier.ends_with('.') {
        format!("{specifier}{name}")
    } else {
        format!("{specifier}.{name}")
    }
}

fn unresolved(
    reason: UnresolvedReason,
    files: Vec<String>,
    compiled: Vec<String>,
) -> PythonResolution {
    PythonResolution::Unresolved {
        reason,
        files,
        compiled,
    }
}

fn outside_roots(files: Vec<String>, compiled: Vec<String>) -> PythonResolution {
    unresolved(UnresolvedReason::PackageOutsideRoots, files, compiled)
}

fn absolute_top_level(module: &str) -> Option<&str> {
    (!module.starts_with('.')).then(|| top_level_name(module))
}

fn merge_candidates(
    resolution: PythonResolution,
    candidates: Vec<PythonResolution>,
) -> PythonResolution {
    let mut files = BTreeSet::new();
    let mut compiled = BTreeSet::new();
    for candidate in std::iter::once(&resolution).chain(&candidates) {
        let (candidate_files, candidate_compiled) = paths_of(candidate);
        files.extend(candidate_files.iter().cloned());
        compiled.extend(candidate_compiled.iter().cloned());
    }
    let files: Vec<String> = files.into_iter().collect();
    let compiled: Vec<String> = compiled.into_iter().collect();
    match resolution {
        PythonResolution::Unresolved { reason, .. } => unresolved(reason, files, compiled),
        PythonResolution::External { .. } if files.is_empty() && compiled.is_empty() => resolution,
        PythonResolution::External { .. } => outside_roots(files, compiled),
        PythonResolution::Files(_) | PythonResolution::Compiled { .. } if compiled.is_empty() => {
            PythonResolution::Files(files)
        }
        PythonResolution::Files(_) | PythonResolution::Compiled { .. } => {
            PythonResolution::Compiled {
                paths: compiled,
                files,
            }
        }
    }
}

fn paths_of(resolution: &PythonResolution) -> (&[String], &[String]) {
    match resolution {
        PythonResolution::Files(files) => (files, &[]),
        PythonResolution::Compiled { paths, files } => (files, paths),
        PythonResolution::Unresolved {
            files, compiled, ..
        } => (files, compiled),
        PythonResolution::External { .. } => (&[], &[]),
    }
}

fn external(top_level: &str) -> PythonResolution {
    PythonResolution::External {
        top_level: top_level.to_string(),
    }
}
