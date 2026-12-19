use tree_sitter::Node;

use super::analysis::{ends_with, ScopeRef};
use super::paths::PathEval;
use super::syntax::Args;
use super::{Extractor, PythonPathKind, PythonSiteKind};

const RESOURCE_MODULES: &[&str] = &["resources", "importlib_resources"];

const RESOURCE_READERS: &[&str] = &[
    "read_text",
    "open_text",
    "open_binary",
    "read_binary",
    "path",
];

const PACKAGE_DATA_CALLS: &[&[&str]] = &[
    &["pkgutil", "get_data"],
    &["pkg_resources", "resource_filename"],
    &["pkg_resources", "resource_string"],
    &["pkg_resources", "resource_stream"],
];

pub(super) fn is_files_function(names: &[String]) -> bool {
    RESOURCE_MODULES
        .iter()
        .any(|module| ends_with(names, &[*module, "files"]))
}

pub(super) fn is_as_file_function(names: &[String]) -> bool {
    RESOURCE_MODULES
        .iter()
        .any(|module| ends_with(names, &[*module, "as_file"]))
}

pub(super) fn files_anchor<'t>(args: &Args<'t>) -> Option<Node<'t>> {
    args.get(0, "anchor").or_else(|| args.keyword("package"))
}

pub(super) fn is_package_reader(names: &[String]) -> bool {
    PACKAGE_DATA_CALLS.iter().any(|call| ends_with(names, call))
        || RESOURCE_MODULES.iter().any(|module| {
            RESOURCE_READERS
                .iter()
                .any(|reader| ends_with(names, &[*module, *reader]))
        })
}

impl<'t> Extractor<'_, 't> {
    pub(super) fn package_reader_call(
        &mut self,
        call: Node<'t>,
        names: Option<&[String]>,
        args: &Args<'t>,
        chain: &[ScopeRef<'t>],
    ) {
        if !names.is_some_and(is_package_reader) {
            return;
        }
        let package = args.get(0, "package");
        let resource = args.get(1, "resource");
        self.resource_package(call, package, chain);
        let evaluated = match (package, resource) {
            (Some(package), Some(resource)) => self
                .analysis
                .package_resource_path(package, resource, chain),
            _ => PathEval::Unknown,
        };
        match evaluated {
            PathEval::Repo(path) => self.push_path_ref(call, PythonPathKind::FileRead, &path),
            PathEval::External => {}
            PathEval::Unknown => {
                let operands: Vec<Node<'t>> = package.into_iter().chain(resource).collect();
                let class = self.analysis.param_class(&operands, chain);
                self.push_site(call, PythonSiteKind::ReaderUnresolved, Some(class));
            }
        }
    }
}
