//! Python module resolver.
//!
//! It maps one import to the tracked files that Python runs for that import.
//! When more than one file can match, it returns each candidate.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::slice;

use icu_normalizer::ComposingNormalizerBorrowed;

use crate::python_index::{module_name, split_parent, ModuleCandidates, PythonModuleIndex};
use crate::python_startup::is_startup_module;

const PACKAGE_INIT: &str = "__init__";
const MAIN_MODULE: &str = "__main__";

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
    roots: &'a [String],
}

impl<'a> PythonResolver<'a> {
    /// Creates a resolver. `roots` are root-relative directories. `""` is the repository root.
    ///
    /// Python puts the directory of a script first on `sys.path`. For a script, the caller adds
    /// that directory to `roots`.
    pub fn new(index: &'a PythonModuleIndex, roots: &'a [String]) -> Self {
        Self { index, roots }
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
        self.or_absolute_names(importer, &specifier, outcome, resolve_in)
    }

    fn resolve_exact(&self, importer: &str, specifier: &str, names: &[&str]) -> Outcome {
        let mut search = match self.search_module(importer, specifier) {
            Ok(search) => search,
            Err(resolution) => return resolution.into(),
        };
        let target_has_code = search.target_has_code;
        let missing_names: Vec<&str> = names
            .iter()
            .copied()
            .filter(|name| search.probe(name).is_none())
            .collect();
        match missing_names.first() {
            Some(name) if !target_has_code => search
                .miss(
                    importer,
                    qualify(specifier, name),
                    top_level_name(specifier),
                )
                .into(),
            _ => Outcome {
                portion_modules: missing_names
                    .iter()
                    .map(|name| qualify(specifier, name))
                    .collect(),
                resolution: search.finish(importer, top_level_name(specifier)),
            },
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
        self.or_absolute_names(importer, &specifier, outcome, resolve_in)
    }

    fn resolve_star_exact(&self, importer: &str, specifier: &str) -> Outcome {
        let mut search = match self.search_module(importer, specifier) {
            Ok(search) => search,
            Err(resolution) => return resolution.into(),
        };
        let is_package_with_code = search.target_has_code && !search.packages.is_empty();
        if search.target_has_code {
            search.add_each_submodule();
        }
        Outcome {
            portion_modules: if is_package_with_code {
                vec![specifier.to_string()]
            } else {
                Vec::new()
            },
            resolution: search.finish(importer, top_level_name(specifier)),
        }
    }

    fn search_module<'s>(
        &'s self,
        importer: &'s str,
        specifier: &str,
    ) -> Result<Search<'s>, PythonResolution> {
        if specifier.is_empty() {
            return Err(unresolved(
                UnresolvedReason::EmptyModuleName,
                Vec::new(),
                Vec::new(),
            ));
        }
        let module_path = specifier.trim_start_matches('.');
        let level = specifier.len() - module_path.len();
        let mut search = if level == 0 {
            Search::from_roots(self.index, self.roots)
        } else {
            match self.relative_packages(importer, level) {
                Some(packages) => Search::from_packages(self.index, self.roots, packages),
                None => {
                    return Err(unresolved(
                        UnresolvedReason::BeyondTopLevelPackage,
                        Vec::new(),
                        Vec::new(),
                    ))
                }
            }
        };

        let segments: Vec<&str> = match module_path {
            "" => Vec::new(),
            path => path.split('.').collect(),
        };
        for (position, segment) in segments.iter().enumerate() {
            if !search.descend(segment) {
                let dots = &specifier[..level];
                let module = format!("{dots}{}", segments[..=position].join("."));
                return Err(search.miss(importer, module, top_level_name(specifier)));
            }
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
        self.or_absolute_names(importer, dotted, outcome, resolve_in)
    }

    /// Resolves the target of `python -m <dotted>` or `runpy.run_module(<dotted>)`.
    ///
    /// Both run the `__main__` module of a package, and an import does not.
    pub fn resolve_main_module(&self, importer: &str, dotted: &str) -> PythonResolution {
        self.or_outside_roots(importer, dotted, |resolver| {
            resolver.resolve_main_module_exact(importer, dotted).into()
        })
        .resolution
    }

    fn resolve_main_module_exact(&self, importer: &str, dotted: &str) -> PythonResolution {
        let mut search = match self.search_module(importer, dotted) {
            Ok(search) => search,
            Err(resolution) => return resolution,
        };
        search.probe(MAIN_MODULE);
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
        let mut search = Search::from_roots(self.index, self.roots);
        let matched = segments
            .iter()
            .take_while(|segment| search.descend(segment))
            .count();
        if matched < segments.len() && !search.target_has_code {
            return search
                .miss(importer, segments[..=matched].join("."), top_level)
                .into();
        }
        Outcome {
            portion_modules: (matched < segments.len())
                .then(|| segments[..=matched].join("."))
                .into_iter()
                .collect(),
            resolution: search.finish(importer, top_level),
        }
    }

    fn or_outside_roots(
        &self,
        importer: &str,
        module: &str,
        resolve: impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> Outcome {
        let (outcome, candidates) = self.with_outside_roots(importer, module, resolve);
        if candidates.is_empty() {
            return outcome;
        }
        merge_candidates(outcome.resolution, candidates).into()
    }

    fn with_outside_roots(
        &self,
        importer: &str,
        module: &str,
        resolve: impl Fn(&PythonResolver<'_>) -> Outcome,
    ) -> (Outcome, Vec<PythonResolution>) {
        let outcome = resolve(self);
        let Some(top_level) = absolute_top_level(module).filter(|name| !is_startup_module(name))
        else {
            return (outcome, Vec::new());
        };
        let mut candidates: Vec<PythonResolution> = self
            .ancestor_directories_with(importer, top_level)
            .iter()
            .map(|directory| {
                resolve(&PythonResolver::new(self.index, slice::from_ref(directory))).resolution
            })
            .filter(|candidate| !matches!(candidate, PythonResolution::External { .. }))
            .collect();
        if can_miss_a_portion_outside_roots(&outcome.resolution)
            || !outcome.portion_modules.is_empty()
        {
            candidates.extend(self.resolve_anywhere(top_level, &outcome.portion_modules, &resolve));
        }
        (outcome, candidates)
    }

    fn or_absolute_names(
        &self,
        importer: &str,
        specifier: &str,
        outcome: Outcome,
        resolve: impl Fn(&PythonResolver<'_>, &str) -> Outcome,
    ) -> PythonResolution {
        let Outcome {
            resolution,
            portion_modules,
        } = outcome;
        if !specifier.starts_with('.')
            || !(is_missing_module(&resolution) || !portion_modules.is_empty())
        {
            return resolution;
        }
        let misses = is_missing_module(&resolution);
        let candidates: Vec<PythonResolution> = absolute_names(importer, specifier)
            .into_iter()
            .flat_map(|(entry, absolute)| {
                if misses {
                    self.candidates_of_missing_name(importer, entry, &absolute, &resolve)
                } else {
                    let required = rebase_modules(&portion_modules, specifier, &absolute);
                    self.candidates_of_portion(entry, &absolute, &required, &resolve)
                }
            })
            .filter(|candidate| !matches!(candidate, PythonResolution::External { .. }))
            .collect();
        if candidates.is_empty() {
            return resolution;
        }
        merge_candidates(resolution, candidates)
    }

    fn candidates_of_portion(
        &self,
        entry: &str,
        absolute: &str,
        required: &[String],
        resolve: &impl Fn(&PythonResolver<'_>, &str) -> Outcome,
    ) -> Vec<PythonResolution> {
        let top_level = top_level_name(absolute);
        if is_startup_module(top_level) {
            return Vec::new();
        }
        let own = (!self.is_root(entry)).then(|| resolve(self, absolute).resolution);
        let outside_roots =
            self.resolve_anywhere(top_level, required, |resolver| resolve(resolver, absolute));
        own.into_iter().chain(outside_roots).collect()
    }

    fn candidates_of_missing_name(
        &self,
        importer: &str,
        entry: &str,
        absolute: &str,
        resolve: &impl Fn(&PythonResolver<'_>, &str) -> Outcome,
    ) -> Vec<PythonResolution> {
        let is_root = self.is_root(entry);
        let top_level = top_level_name(absolute);
        if is_root
            && !self
                .index
                .directories_with(top_level)
                .any(|directory| !self.is_root(directory))
        {
            return Vec::new();
        }
        let (outcome, outside_roots) =
            self.with_outside_roots(importer, absolute, |resolver| resolve(resolver, absolute));
        let own = (!is_root).then_some(outcome.resolution);
        own.into_iter().chain(outside_roots).collect()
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
        if roots.is_empty() {
            return None;
        }
        match resolve(&PythonResolver::new(self.index, &roots)).resolution {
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
        let mut roots: Vec<String> = self
            .index
            .directories_with(top_level)
            .filter(|directory| !self.is_root(directory))
            .filter(|directory| {
                portion_modules.is_empty()
                    || portion_modules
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
        self.roots.iter().any(|root| root == directory)
    }

    fn relative_packages<'s>(&'s self, importer: &'s str, level: usize) -> Option<Vec<&'s str>> {
        let base = relative_base(importer, level)?;
        let mut packages = vec![base];
        let mut is_below_a_root = false;
        for root in self.roots {
            let Some(name) = path_below(base, root) else {
                continue;
            };
            is_below_a_root = true;
            for package in directories_named(self.index, self.roots, name) {
                if !packages.contains(&package) {
                    packages.push(package);
                }
            }
        }
        is_below_a_root.then_some(packages)
    }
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

struct Search<'s> {
    index: &'s PythonModuleIndex,
    roots: &'s [String],
    packages: Vec<&'s str>,
    files: BTreeSet<&'s str>,
    compiled: BTreeSet<&'s str>,
    is_first_party: bool,
    target_has_code: bool,
}

#[derive(Default)]
struct Matched<'s> {
    packages: Vec<&'s str>,
    has_code: bool,
}

impl<'s> Search<'s> {
    fn from_roots(index: &'s PythonModuleIndex, roots: &'s [String]) -> Self {
        Self {
            index,
            roots,
            packages: roots.iter().map(String::as_str).collect(),
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: false,
            target_has_code: false,
        }
    }

    fn from_packages(
        index: &'s PythonModuleIndex,
        roots: &'s [String],
        packages: Vec<&'s str>,
    ) -> Self {
        let target_has_code = packages
            .iter()
            .any(|package| is_regular_package(index, package));
        Self {
            index,
            roots,
            packages,
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: true,
            target_has_code,
        }
    }

    fn descend(&mut self, name: &str) -> bool {
        let Some(matched) = self.probe(name) else {
            return false;
        };
        self.packages = matched.packages;
        self.target_has_code = matched.has_code;
        true
    }

    fn probe(&mut self, name: &str) -> Option<Matched<'s>> {
        let index = self.index;
        let mut matched: Option<Matched<'s>> = None;
        for package in &self.packages {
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

    fn add_each_submodule(&mut self) {
        let index = self.index;
        let names: Vec<&'s str> = self
            .packages
            .iter()
            .flat_map(|package| index.module_names(package))
            .filter(|name| *name != PACKAGE_INIT)
            .collect();
        for name in names {
            self.probe(name);
        }
    }

    fn miss(self, importer: &str, module: String, top_level: &str) -> PythonResolution {
        if !self.is_first_party {
            return external(top_level);
        }
        let importer_packages = package_chain(self.index, self.roots, importer);
        let files = after_importer(importer, &importer_packages, self.files);
        let compiled = after_importer(importer, &importer_packages, self.compiled);
        unresolved(UnresolvedReason::MissingModule { module }, files, compiled)
    }

    fn finish(self, importer: &str, top_level: &str) -> PythonResolution {
        if !self.is_first_party {
            return external(top_level);
        }
        let importer_packages = package_chain(self.index, self.roots, importer);
        let files = after_importer(importer, &importer_packages, self.files);
        let paths = after_importer(importer, &importer_packages, self.compiled);
        if paths.is_empty() {
            PythonResolution::Files(files)
        } else {
            PythonResolution::Compiled { paths, files }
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
    roots: &[String],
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

fn deepest_root_containing<'r>(roots: &'r [String], path: &str) -> Option<&'r str> {
    roots
        .iter()
        .map(String::as_str)
        .filter(|root| is_below(path, root))
        .max_by_key(|root| root.len())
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
    roots: &'s [String],
    path: &str,
) -> Vec<&'s str> {
    let mut directories: Vec<&'s str> = roots.iter().map(String::as_str).collect();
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

fn rebase_modules(modules: &[String], specifier: &str, absolute: &str) -> Vec<String> {
    modules
        .iter()
        .filter_map(|module| module.strip_prefix(specifier))
        .map(|tail| match tail.trim_start_matches('.') {
            "" => absolute.to_string(),
            tail => format!("{absolute}.{tail}"),
        })
        .collect()
}

fn absolute_names<'i>(importer: &'i str, specifier: &str) -> Vec<(&'i str, String)> {
    let module_path = specifier.trim_start_matches('.');
    let level = specifier.len() - module_path.len();
    let Some(base) = relative_base(importer, level) else {
        return Vec::new();
    };
    std::iter::successors(parent_directory(base), |&directory| {
        parent_directory(directory)
    })
    .filter_map(|entry| Some((entry, path_below(base, entry)?)))
    .map(|(entry, package)| {
        let package = package.replace('/', ".");
        let name = if module_path.is_empty() {
            package
        } else {
            format!("{package}.{module_path}")
        };
        (entry, name)
    })
    .collect()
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

fn is_missing_module(resolution: &PythonResolution) -> bool {
    matches!(
        resolution,
        PythonResolution::Unresolved {
            reason: UnresolvedReason::MissingModule { .. },
            ..
        }
    )
}

fn can_miss_a_portion_outside_roots(resolution: &PythonResolution) -> bool {
    matches!(resolution, PythonResolution::External { .. }) || is_missing_module(resolution)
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
