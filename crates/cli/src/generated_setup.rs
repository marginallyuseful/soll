use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use soll_core::path::RootRelativePath;
use soll_core::Vfs;
use soll_discovery::IgnoreRules;
use soll_facts::custom::traits::FileFilter;
use soll_graph::reducer::builtins::resolve_utils::{is_relative_specifier, resolve_relative_base};
use soll_graph::types::EdgeKind;
use soll_plugin::builtins::generated::comment_syntax::CommentSyntax;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::header::parse_header;
use soll_plugin::builtins::generated_sources::config::{parse_rules, GeneratedSourceRule};
use soll_plugin::builtins::generated_sources::reducer::workspace_output_bases;
use soll_resolver::typescript::strip_vite_query;

use crate::graph_builder::DiagnoseBuild;

const OUTPUT_EXTENSIONS: [&str; 7] = [".d.ts", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".jsx"];
const GENERATOR_SUFFIXES: [&str; 4] = ["_grpc_pb", "_pb", ".pb", ".gen"];
const CODE_EXTENSIONS: [&str; 9] = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "map"];
const SCRIPT_EXTENSIONS: [&str; 8] = ["mjs", "js", "cjs", "ts", "mts", "cts", "sh", "py"];
const HEADER_DIRECTORIES: [&str; 4] = ["dist", "build", "generated", "out"];
const HEADER_SCAN_BYTES: u64 = 4096;

/// A rule for `[plugins.generated-sources]` and the number of imports that it resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRule {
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

/// The values that `diagnose --write` adds for the two generated-file plugins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedSetup {
    /// Rules of `[plugins.generated-sources]`.
    pub rules: Vec<SourceRule>,
    /// Groups of imports that no rule covers.
    pub uncovered: Vec<UncoveredGroup>,
    /// Globs of `[plugins.generated] files`.
    pub generated_files: Vec<String>,
}

impl GeneratedSetup {
    /// Detects the setup from the diagnose build of the repository at `root`.
    pub fn detect(build: &DiagnoseBuild, root: &Path, vfs: &dyn Vfs) -> Self {
        let ignore_rules = IgnoreRules::load(root, &build.files);
        let manifests = ManifestCache::new(vfs);
        let outputs = unresolved_outputs(build, root, &manifests, &ignore_rules);
        let (rules, uncovered) = plan_rules(&outputs, &build.files, root, &manifests);
        Self {
            rules,
            uncovered,
            generated_files: header_file_globs(&build.files, root),
        }
    }

    /// Merges the generated-file sections of an existing `soll.toml` into the detected values.
    ///
    /// Existing rules come first in their order. A detected rule with the output of an existing
    /// rule is dropped, so the existing rule wins. The globs of both sources are sorted and
    /// deduplicated. A group of uncovered imports is dropped when a rule has an output below its
    /// directory. Returns an error text when a section of the file does not parse.
    pub fn merge_existing(&mut self, existing_toml: &str) -> Result<(), String> {
        let parsed: toml::Value =
            toml::from_str(existing_toml).map_err(|error| format!("soll.toml: {error}"))?;
        let generated_files = match plugin_section(&parsed, "generated") {
            Some(section) => {
                GeneratedConfig::from_toml(section)
                    .map_err(|error| section_error("generated", &error))?
                    .files
            }
            None => Vec::new(),
        };
        let existing_rules = match plugin_section(&parsed, "generated-sources") {
            Some(section) => {
                parse_rules(section).map_err(|error| section_error("generated-sources", &error))?
            }
            None => Vec::new(),
        };

        let mut rules: Vec<SourceRule> = existing_rules
            .iter()
            .map(|rule| SourceRule {
                output: rule.output().to_string(),
                sources: rule.sources().map(str::to_string).collect(),
                imports: 0,
            })
            .collect();
        for detected in std::mem::take(&mut self.rules) {
            match rules.iter_mut().find(|rule| rule.output == detected.output) {
                Some(existing) if existing.sources == detected.sources => {
                    existing.imports = detected.imports;
                }
                Some(_) => {}
                None => rules.push(detected),
            }
        }
        self.rules = rules;

        self.generated_files.extend(generated_files);
        self.generated_files.sort_unstable();
        self.generated_files.dedup();
        let rules = &self.rules;
        self.uncovered.retain(|group| {
            let prefix = format!("{}/", group.directory);
            !rules.iter().any(|rule| rule.output.starts_with(&prefix))
        });
        Ok(())
    }
}

fn plugin_section<'a>(parsed: &'a toml::Value, name: &str) -> Option<&'a toml::Value> {
    parsed
        .get("plugins")
        .and_then(|plugins| plugins.get(name))
        .filter(|section| section.is_table())
}

fn section_error(name: &str, error: &str) -> String {
    format!("soll.toml [plugins.{name}]: {error}")
}

struct ManifestCache<'a> {
    inner: &'a dyn Vfs,
    manifests: Mutex<HashMap<PathBuf, Result<String, io::ErrorKind>>>,
}

impl<'a> ManifestCache<'a> {
    fn new(inner: &'a dyn Vfs) -> Self {
        Self {
            inner,
            manifests: Mutex::new(HashMap::new()),
        }
    }
}

impl Vfs for ManifestCache<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if path.file_name().is_none_or(|name| name != "package.json") {
            return self.inner.read_to_string(path);
        }
        let mut manifests = self
            .manifests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        manifests
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                self.inner
                    .read_to_string(path)
                    .map_err(|error| error.kind())
            })
            .clone()
            .map_err(io::Error::from)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

/// An unresolved import with the output file that it names and the ignored directory above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedOutput {
    /// Root-relative path of the first target candidate of the import.
    pub output: String,
    /// Shallowest ignored directory of the output.
    pub ignored_directory: String,
}

fn unresolved_outputs(
    build: &DiagnoseBuild,
    root: &Path,
    vfs: &dyn Vfs,
    ignore_rules: &IgnoreRules,
) -> Vec<UnresolvedOutput> {
    let interner = &build.result.interner;
    let mut workspace_bases: HashMap<&str, Option<String>> = HashMap::new();
    let mut outputs = Vec::new();
    for edge in build
        .result
        .graph
        .edge_arena()
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Unresolved)
    {
        let specifier = strip_vite_query(interner.resolve(edge.to.0));
        let from_file = Path::new(interner.resolve(edge.from.0));
        let base = if is_relative_specifier(specifier) {
            resolve_relative_base(specifier, from_file)
        } else {
            workspace_bases
                .entry(specifier)
                .or_insert_with(|| {
                    workspace_output_bases(specifier, &build.topology, root, vfs, |_| true)
                        .into_iter()
                        .next()
                })
                .clone()
        };
        let Some(base) = base else {
            continue;
        };
        let Some(ignored_directory) = ignore_rules.ignored_prefix(&base) else {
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

/// Groups unresolved outputs and pairs each group with one input pattern.
///
/// A group is the ignored directory and the output suffix (generator suffix and extension).
/// The group becomes a rule when one input pattern covers every output of the group and the
/// existing rule parser accepts the rule.
pub fn plan_rules(
    outputs: &[UnresolvedOutput],
    files: &[String],
    root: &Path,
    vfs: &dyn Vfs,
) -> (Vec<SourceRule>, Vec<UncoveredGroup>) {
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
            Some(sources) => rules.push(SourceRule {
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

fn header_file_globs(files: &[String], root: &Path) -> Vec<String> {
    let header_files: Vec<&String> = files
        .iter()
        .filter(|file| {
            let mut components = file.split('/');
            let name = components.next_back().unwrap_or("");
            components.any(|component| HEADER_DIRECTORIES.contains(&component))
                && CommentSyntax::for_path(Path::new(name)).is_some()
        })
        .filter(|file| has_header(&root.join(file)))
        .collect();

    let mut groups: BTreeMap<(usize, String), Vec<&str>> = BTreeMap::new();
    for file in header_files {
        let extension = file.rsplit_once('.').map_or("", |(_, extension)| extension);
        groups
            .entry((file.split('/').count(), extension.to_string()))
            .or_default()
            .push(file);
    }

    let header_set: BTreeSet<&str> = groups.values().flatten().copied().collect();
    let mut globs = Vec::new();
    for ((_, extension), members) in groups {
        let glob = common_glob(&members, &extension);
        let filter = FileFilter::Glob(vec![glob.clone()]);
        let overmatches = files.iter().any(|file| {
            filter.matches(&RootRelativePath::new(file)) && !header_set.contains(file.as_str())
        });
        if overmatches {
            globs.extend(members.iter().map(|member| member.to_string()));
        } else {
            globs.push(glob);
        }
    }
    globs.sort_unstable();
    globs.dedup();
    globs
}

fn common_glob(members: &[&str], extension: &str) -> String {
    let split: Vec<Vec<&str>> = members
        .iter()
        .map(|member| member.split('/').collect())
        .collect();
    let depth = split[0].len();
    let mut segments: Vec<String> = (0..depth - 1)
        .map(|position| {
            let first = split[0][position];
            if split.iter().all(|parts| parts[position] == first) {
                first.to_string()
            } else {
                "*".to_string()
            }
        })
        .collect();
    segments.push(format!("*.{extension}"));
    segments.join("/")
}

fn has_header(path: &Path) -> bool {
    let Some(syntax) = CommentSyntax::for_path(path) else {
        return false;
    };
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::new();
    if file.take(HEADER_SCAN_BYTES).read_to_end(&mut head).is_err() {
        return false;
    }
    parse_header(&String::from_utf8_lossy(&head), &syntax).is_some()
}

fn start_section(text: &mut String) {
    if !text.ends_with("\n\n") {
        text.push('\n');
    }
}

fn quoted(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}

fn imports_text(count: usize) -> String {
    format!("{count} unresolved import(s)")
}

/// Appends the generated-file sections of `setup` to the recommendation `toml`.
///
/// A group of imports without a rule gives one comment line with its import count.
pub fn append_generated_setup(toml: &str, setup: &GeneratedSetup) -> String {
    let mut text = toml.to_string();
    if !setup.generated_files.is_empty() {
        start_section(&mut text);
        let files: Vec<String> = setup.generated_files.iter().map(|g| quoted(g)).collect();
        text.push_str(&format!(
            "[plugins.generated]\nfiles = [{}]\n",
            files.join(", ")
        ));
    }
    let uncovered_lines: Vec<String> = setup
        .uncovered
        .iter()
        .map(|group| {
            format!(
                "# {} into the ignored directory {} have no consistent source pattern",
                imports_text(group.imports),
                group.directory
            )
        })
        .collect();
    if setup.rules.is_empty() && uncovered_lines.is_empty() {
        return text;
    }
    start_section(&mut text);
    if !setup.rules.is_empty() {
        text.push_str("[plugins.generated-sources]\n");
    }
    for line in &uncovered_lines {
        text.push_str(line);
        text.push('\n');
    }
    if !setup.rules.is_empty() {
        text.push_str("rules = [\n");
        for rule in &setup.rules {
            let sources: Vec<String> = rule.sources.iter().map(|s| quoted(s)).collect();
            if rule.imports > 0 {
                text.push_str(&format!(
                    "  # {} resolved by this rule\n",
                    imports_text(rule.imports)
                ));
            }
            text.push_str(&format!(
                "  {{ output = {}, sources = [{}] }},\n",
                quoted(&rule.output),
                sources.join(", ")
            ));
        }
        text.push_str("]\n");
    }
    text
}
