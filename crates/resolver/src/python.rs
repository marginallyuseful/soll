//! Python module resolver.
//!
//! It maps one import to the tracked files that Python runs for that import.
//! When more than one file can match, it returns each candidate.

use std::collections::BTreeSet;
use std::fmt;

use crate::python_index::{module_name, split_parent, ModuleCandidates, PythonModuleIndex};

const PACKAGE_INIT: &str = "__init__";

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
    External { top_level: String },
    /// The import points into the repository, but no tracked module matches.
    /// `files` has the `.py` files that Python runs before the import fails.
    Unresolved {
        reason: UnresolvedReason,
        files: Vec<String>,
    },
}

/// Why an import that points into the repository has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedReason {
    /// `module` is the first dotted name that has no tracked file or directory.
    MissingModule { module: String },
    /// The dots of a relative import go above each root that contains the importer.
    BeyondTopLevelPackage,
}

impl fmt::Display for UnresolvedReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModule { module } => {
                write!(formatter, "the repository has no module `{module}`")
            }
            Self::BeyondTopLevelPackage => {
                formatter.write_str("the relative import goes above the top-level package")
            }
        }
    }
}

/// Resolves Python imports against a [`PythonModuleIndex`] and a list of roots.
///
/// A missed file is a missed test, so the resolver searches each root and keeps each match.
pub struct PythonResolver<'a> {
    index: &'a PythonModuleIndex,
    roots: &'a [String],
}

impl<'a> PythonResolver<'a> {
    /// Creates a resolver. `roots` are root-relative directories. `""` is the repository root.
    pub fn new(index: &'a PythonModuleIndex, roots: &'a [String]) -> Self {
        Self { index, roots }
    }

    /// Resolves an import statement in `importer`.
    ///
    /// `specifier` is the dotted module path with its leading dots. `names` are the names after
    /// `import` in a `from` import. A name that is a submodule adds the file of that submodule.
    pub fn resolve(&self, importer: &str, specifier: &str, names: &[&str]) -> PythonResolution {
        let mut search = match self.search_module(importer, specifier) {
            Ok(search) => search,
            Err(resolution) => return resolution,
        };
        let target_has_code = search.target_has_code;
        let mut found_submodule = false;
        for name in names {
            found_submodule |= search.probe(name).is_some();
        }
        match names.first() {
            Some(name) if !found_submodule && !target_has_code => search.miss(
                importer,
                qualify(specifier, name),
                top_level_name(specifier),
            ),
            _ => search.finish(importer, top_level_name(specifier)),
        }
    }

    /// Resolves `from <specifier> import *` in `importer`.
    ///
    /// `__all__` of a package can name each of its submodules, and soll does not read `__all__`.
    /// So the result also has each direct submodule of the package.
    pub fn resolve_star(&self, importer: &str, specifier: &str) -> PythonResolution {
        let mut search = match self.search_module(importer, specifier) {
            Ok(search) => search,
            Err(resolution) => return resolution,
        };
        if search.target_has_code {
            search.add_each_submodule();
        }
        search.finish(importer, top_level_name(specifier))
    }

    fn search_module<'s>(
        &'s self,
        importer: &'s str,
        specifier: &str,
    ) -> Result<Search<'s>, PythonResolution> {
        let module_path = specifier.trim_start_matches('.');
        let level = specifier.len() - module_path.len();
        let mut search = if level == 0 {
            Search::from_roots(self.index, self.roots)
        } else {
            match self.relative_base(importer, level) {
                Some(base) => Search::from_package(self.index, base),
                None => {
                    return Err(unresolved(
                        UnresolvedReason::BeyondTopLevelPackage,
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
    /// It adds the files of each prefix that is a module. The names after the last module are
    /// attributes.
    pub fn resolve_string_target(&self, importer: &str, dotted: &str) -> PythonResolution {
        let segments: Vec<&str> = dotted.split('.').collect();
        let top_level = segments[0];
        let mut search = Search::from_roots(self.index, self.roots);
        let matched = segments
            .iter()
            .take_while(|segment| search.descend(segment))
            .count();
        if matched < segments.len() && !search.target_has_code {
            return search.miss(importer, segments[..=matched].join("."), top_level);
        }
        search.finish(importer, top_level)
    }

    fn relative_base<'i>(&self, importer: &'i str, level: usize) -> Option<&'i str> {
        let mut base = parent_directory(importer)?;
        for _ in 1..level {
            base = parent_directory(base)?;
        }
        self.roots
            .iter()
            .any(|root| is_below(base, root))
            .then_some(base)
    }
}

struct Search<'s> {
    index: &'s PythonModuleIndex,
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
            packages: roots.iter().map(String::as_str).collect(),
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: false,
            target_has_code: false,
        }
    }

    fn from_package(index: &'s PythonModuleIndex, package: &'s str) -> Self {
        Self {
            index,
            packages: vec![package],
            files: BTreeSet::new(),
            compiled: BTreeSet::new(),
            is_first_party: true,
            target_has_code: is_regular_package(index, package),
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
        let importer_packages = package_chain(self.index, importer);
        let files = after_importer(importer, &importer_packages, self.files);
        unresolved(UnresolvedReason::MissingModule { module }, files)
    }

    fn finish(self, importer: &str, top_level: &str) -> PythonResolution {
        if !self.is_first_party {
            return external(top_level);
        }
        let importer_packages = package_chain(self.index, importer);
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

fn package_chain<'i>(index: &PythonModuleIndex, importer: &'i str) -> Vec<&'i str> {
    std::iter::successors(parent_directory(importer), |&directory| {
        parent_directory(directory)
    })
    .take_while(|directory| is_regular_package(index, directory))
    .collect()
}

fn is_regular_package(index: &PythonModuleIndex, directory: &str) -> bool {
    index
        .lookup(directory, PACKAGE_INIT)
        .is_some_and(ModuleCandidates::has_code)
}

fn is_below(path: &str, directory: &str) -> bool {
    match path.strip_prefix(directory) {
        Some(rest) if directory.is_empty() => !rest.is_empty(),
        Some(rest) => rest.starts_with('/'),
        None => false,
    }
}

fn parent_directory(path: &str) -> Option<&str> {
    (!path.is_empty()).then(|| split_parent(path).0)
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

fn unresolved(reason: UnresolvedReason, files: Vec<String>) -> PythonResolution {
    PythonResolution::Unresolved { reason, files }
}

fn external(top_level: &str) -> PythonResolution {
    PythonResolution::External {
        top_level: top_level.to_string(),
    }
}
