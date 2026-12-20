use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde::Deserialize;
use soll_core::{Vfs, WorkspaceTopology};
use soll_graph::reducer::builtins::resolve_utils::{is_relative_specifier, resolve_relative_base};
use soll_resolver::typescript::strip_vite_query;

use super::config::GeneratedSourceRule;
use super::reducer::workspace_output_bases;

const OUTPUT_EXTENSIONS: [&str; 7] = [".d.ts", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".jsx"];
const GENERATOR_SUFFIXES: [&str; 4] = ["_grpc_pb", "_pb", ".pb", ".gen"];
const CODE_EXTENSIONS: [&str; 9] = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "map"];
const SCRIPT_EXTENSIONS: [&str; 8] = ["mjs", "js", "cjs", "ts", "mts", "cts", "sh", "py"];

/// A rule that [`suggest_rules`] proposes and the number of imports that it resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedRule {
    /// Output pattern with the `{path}` placeholder.
    pub output: String,
    /// Source patterns: the input pattern first, then the generator scripts.
    pub sources: Vec<String>,
    /// Number of unresolved imports that the rule resolves.
    pub imports: usize,
}

/// A group of unresolved imports into one ignored directory that has no consistent source pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UncoveredGroup {
    /// The ignored directory of the group.
    pub directory: String,
    /// Number of unresolved imports in the group.
    pub imports: usize,
}

/// An import that the graph build could not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnresolvedImport<'a> {
    /// The specifier as written in the importing file.
    pub specifier: &'a str,
    /// Root-relative path of the importing file.
    pub from_file: &'a str,
}

/// The facts of a build that [`suggest_rules`] reads.
pub struct BuildFacts<'a> {
    /// Root-relative paths of the discovered files.
    pub files: &'a [String],
    /// Absolute path of the repository root.
    pub root: &'a Path,
    /// Workspace package topology of the build.
    pub topology: &'a WorkspaceTopology,
    /// File system that reads the `package.json` files.
    pub vfs: &'a dyn Vfs,
    /// Returns the shallowest ignored prefix of a root-relative path, or `None`.
    pub ignored_prefix: &'a dyn Fn(&str) -> Option<String>,
}

/// The rules and the uncovered groups that [`suggest_rules`] finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSuggestion {
    /// Rules for `[plugins.generated-sources]`.
    pub rules: Vec<SuggestedRule>,
    /// Groups of imports that no rule covers.
    pub uncovered: Vec<UncoveredGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnresolvedOutput {
    output: String,
    ignored_directory: String,
}

fn unresolved_outputs(
    imports: &[UnresolvedImport<'_>],
    facts: &BuildFacts<'_>,
) -> Vec<UnresolvedOutput> {
    let mut outputs = Vec::new();
    for import in imports {
        let specifier = strip_vite_query(import.specifier);
        let base = if is_relative_specifier(specifier) {
            resolve_relative_base(specifier, Path::new(import.from_file))
        } else {
            workspace_output_bases(specifier, facts.topology, facts.root, facts.vfs, |_| true)
                .into_iter()
                .next()
        };
        let Some(base) = base else {
            continue;
        };
        let Some(ignored_directory) = (facts.ignored_prefix)(&base) else {
            continue;
        };
        if ignored_directory
            .split('/')
            .any(|component| component == "node_modules")
        {
            continue;
        }
        outputs.push(UnresolvedOutput {
            output: base,
            ignored_directory,
        });
    }
    outputs
}

/// Proposes `[plugins.generated-sources]` rules for the unresolved imports of a build.
///
/// An import counts when it names an output below a directory that git ignores and not below
/// `node_modules`. The function groups the outputs by the ignored directory and the output
/// suffix (generator suffix and extension). A group becomes a rule when one input pattern
/// covers every output of the group and [`GeneratedSourceRule::new`] accepts the rule. Other
/// groups are returned as uncovered.
pub fn suggest_rules(imports: &[UnresolvedImport<'_>], facts: &BuildFacts<'_>) -> RuleSuggestion {
    let outputs = unresolved_outputs(imports, facts);
    let (rules, uncovered) = plan_rules(&outputs, facts.files, facts.root, facts.vfs);
    RuleSuggestion { rules, uncovered }
}

fn split_output(relative: &str) -> (String, String) {
    let extension = OUTPUT_EXTENSIONS
        .iter()
        .find(|extension| relative.ends_with(**extension))
        .copied()
        .unwrap_or("");
    let stem = &relative[..relative.len() - extension.len()];
    GENERATOR_SUFFIXES
        .iter()
        .find(|suffix| stem.len() > suffix.len() && stem.ends_with(**suffix))
        .map_or_else(
            || (stem.to_string(), extension.to_string()),
            |suffix| {
                (
                    stem[..stem.len() - suffix.len()].to_string(),
                    format!("{suffix}{extension}"),
                )
            },
        )
}

fn stem_index(files: &[String]) -> HashMap<&str, Vec<&str>> {
    let mut index: HashMap<&str, Vec<&str>> = HashMap::new();
    for file in files {
        let name = file.rsplit('/').next().unwrap_or(file);
        if let Some((stem, extension)) = name.rsplit_once('.') {
            if !CODE_EXTENSIONS.contains(&extension) && !stem.is_empty() {
                index.entry(stem).or_default().push(file);
            }
        }
    }
    index
}

fn input_patterns(path: &str, index: &HashMap<&str, Vec<&str>>, ignored: &str) -> BTreeSet<String> {
    let last = path.rsplit('/').next().unwrap_or(path);
    let ignored_prefix = format!("{ignored}/");
    index
        .get(last)
        .into_iter()
        .flatten()
        .filter(|file| !file.starts_with(&ignored_prefix))
        .filter_map(|file| {
            let extension = file.rsplit_once('.')?.1;
            let prefix = file.strip_suffix(&format!("{path}.{extension}"))?;
            (prefix.is_empty() || prefix.ends_with('/'))
                .then(|| format!("{prefix}{{path}}.{extension}"))
        })
        .collect()
}

#[derive(Deserialize, Default)]
struct PackageScripts {
    #[serde(default)]
    scripts: BTreeMap<String, String>,
}

fn generator_scripts(
    ignored_directory: &str,
    files: &HashSet<&str>,
    root: &Path,
    vfs: &dyn Vfs,
) -> Vec<String> {
    let mut directory = ignored_directory;
    let package_directory = loop {
        directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        let manifest = join(directory, "package.json");
        if files.contains(manifest.as_str()) {
            break directory;
        }
        if directory.is_empty() {
            return Vec::new();
        }
    };
    let manifest = join(package_directory, "package.json");
    let package: PackageScripts = vfs
        .read_to_string(&root.join(&manifest))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let ignored_prefix = format!("{ignored_directory}/");
    let mut scripts: Vec<String> = Vec::new();
    for command in package
        .scripts
        .iter()
        .filter(|(name, _)| is_generate_script(name))
        .map(|(_, command)| command)
    {
        for token in command.split_whitespace() {
            let token = token.trim_matches(|c| c == '"' || c == '\'');
            let token = token.strip_prefix("./").unwrap_or(token);
            let is_script = token
                .rsplit_once('.')
                .is_some_and(|(_, extension)| SCRIPT_EXTENSIONS.contains(&extension));
            let path = join(package_directory, token);
            if is_script
                && !token.contains("..")
                && !path.starts_with(&ignored_prefix)
                && files.contains(path.as_str())
                && !scripts.contains(&path)
            {
                scripts.push(path);
            }
        }
    }
    scripts
}

fn is_generate_script(name: &str) -> bool {
    name.starts_with("gen") || name.contains("generate") || name.contains("codegen")
}

fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_string()
    } else {
        format!("{directory}/{name}")
    }
}

fn plan_rules(
    outputs: &[UnresolvedOutput],
    files: &[String],
    root: &Path,
    vfs: &dyn Vfs,
) -> (Vec<SuggestedRule>, Vec<UncoveredGroup>) {
    let mut groups: BTreeMap<(String, String), (BTreeSet<String>, usize)> = BTreeMap::new();
    let mut whole_ignored: BTreeMap<String, usize> = BTreeMap::new();
    for unresolved in outputs {
        let Some(relative) = unresolved
            .output
            .strip_prefix(&format!("{}/", unresolved.ignored_directory))
        else {
            *whole_ignored
                .entry(unresolved.ignored_directory.clone())
                .or_default() += 1;
            continue;
        };
        let (path, suffix) = split_output(relative);
        let group = groups
            .entry((unresolved.ignored_directory.clone(), suffix))
            .or_default();
        group.0.insert(path);
        group.1 += 1;
    }

    let index = if groups.is_empty() {
        HashMap::new()
    } else {
        stem_index(files)
    };
    let file_set: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut rules = Vec::new();
    let mut uncovered: BTreeMap<String, usize> = whole_ignored;
    for ((directory, suffix), (paths, imports)) in groups {
        let output = format!("{directory}/{{path}}{suffix}");
        let rule = common_input_pattern(&paths, &index, &directory).and_then(|input| {
            let mut sources = vec![input];
            sources.extend(generator_scripts(&directory, &file_set, root, vfs));
            let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
            GeneratedSourceRule::new(&output, &source_refs)
                .ok()
                .map(|_| sources)
        });
        match rule {
            Some(sources) => rules.push(SuggestedRule {
                output,
                sources,
                imports,
            }),
            None => *uncovered.entry(directory).or_default() += imports,
        }
    }
    let uncovered = uncovered
        .into_iter()
        .map(|(directory, imports)| UncoveredGroup { directory, imports })
        .collect();
    (rules, uncovered)
}

fn common_input_pattern(
    paths: &BTreeSet<String>,
    index: &HashMap<&str, Vec<&str>>,
    ignored: &str,
) -> Option<String> {
    let mut common: Option<BTreeSet<String>> = None;
    for path in paths {
        let patterns = input_patterns(path, index, ignored);
        common = Some(match common {
            Some(known) => known.intersection(&patterns).cloned().collect(),
            None => patterns,
        });
    }
    let mut common = common?.into_iter();
    let pattern = common.next()?;
    common.next().is_none().then_some(pattern)
}
