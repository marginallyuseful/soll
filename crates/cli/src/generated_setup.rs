use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use soll_core::Vfs;
use soll_discovery::IgnoreRules;
use soll_graph::types::EdgeKind;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::suggest::{glob_matches_any_file, suggest_globs};
use soll_plugin::builtins::generated_sources::config::{
    GeneratedSourceRule, GeneratedSourcesConfig,
};
use soll_plugin::builtins::generated_sources::suggest::{
    suggest_rules, BuildFacts, SuggestedRule, UncoveredGroup, UnresolvedImport,
};
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

use crate::graph_builder::DiagnoseBuild;

/// The values that `diagnose --write` adds for the two generated-file plugins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedSetup {
    /// Rules of `[plugins.generated-sources]`.
    pub rules: Vec<SuggestedRule>,
    /// Groups of imports that no rule covers.
    pub uncovered: Vec<UncoveredGroup>,
    /// Globs of `[plugins.generated] files`.
    pub generated_files: Vec<String>,
}

impl GeneratedSetup {
    /// Detects the setup from the diagnose build of the repository at `root`.
    ///
    /// The plugin crate holds the detection. This function reads the unresolved imports of the
    /// graph and calls [`suggest_rules`] and [`suggest_globs`].
    pub fn detect(build: &DiagnoseBuild, root: &Path, vfs: &dyn Vfs) -> Self {
        let ignore_rules = IgnoreRules::load(root, &build.files);
        let manifests = ManifestCache::new(vfs);
        let interner = &build.result.interner;
        let imports: Vec<UnresolvedImport<'_>> = build
            .result
            .graph
            .edge_arena()
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Unresolved)
            .map(|edge| UnresolvedImport {
                specifier: interner.resolve(edge.to.0),
                from_file: interner.resolve(edge.from.0),
            })
            .collect();
        let ignored_prefix = |path: &str| ignore_rules.ignored_prefix(path);
        let suggestion = suggest_rules(
            &imports,
            &BuildFacts {
                files: &build.files,
                root,
                topology: &build.topology,
                vfs: &manifests,
                ignored_prefix: &ignored_prefix,
            },
        );
        Self {
            rules: suggestion.rules,
            uncovered: suggestion.uncovered,
            generated_files: suggest_globs(&build.files, root),
        }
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

fn quoted(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}

fn value_prefix(value: &Value) -> &str {
    value
        .decor()
        .prefix()
        .and_then(|prefix| prefix.as_str())
        .unwrap_or("")
}

fn is_multiline(array: &Array) -> bool {
    array.iter().any(|value| value_prefix(value).contains('\n'))
        || array
            .trailing()
            .as_str()
            .is_some_and(|trailing| trailing.contains('\n'))
}

fn push_entry(array: &mut Array, mut value: Value, multiline: bool) {
    if !multiline {
        array.push(value);
        return;
    }
    value.decor_mut().set_prefix("\n  ");
    value.decor_mut().set_suffix("");
    array.push_formatted(value);
    if !array
        .trailing()
        .as_str()
        .is_some_and(|trailing| trailing.contains('\n'))
    {
        array.set_trailing("\n");
    }
    array.set_trailing_comma(true);
}

fn clean_copy(table: &Table) -> Table {
    let mut copy = Table::new();
    *copy.decor_mut() = table.decor().clone();
    for (key, item) in table.iter() {
        match table.get_key_value(key) {
            Some((formatted, _)) => copy.insert_formatted(formatted, item.clone()),
            None => copy.insert(key, item.clone()),
        };
    }
    copy
}

fn replace_scalars(existing: &mut Table, fresh: &Table) {
    for (key, item) in fresh.iter() {
        if let Some(fresh_table) = item.as_table() {
            match existing.get_mut(key) {
                Some(current) => {
                    if let Some(current) = current.as_table_mut() {
                        replace_scalars(current, fresh_table);
                    }
                }
                None => {
                    existing.insert(key, Item::Table(clean_copy(fresh_table)));
                }
            }
            continue;
        }
        match existing.get_mut(key) {
            Some(current) => {
                if let (Some(current_value), Some(fresh_value)) =
                    (current.as_value(), item.as_value())
                {
                    let mut value = fresh_value.clone();
                    *value.decor_mut() = current_value.decor().clone();
                    *current = Item::Value(value);
                }
            }
            None => match fresh.get_key_value(key) {
                Some((fresh_key, _)) => {
                    existing.insert_formatted(fresh_key, item.clone());
                }
                None => {
                    existing.insert(key, item.clone());
                }
            },
        }
    }
}

fn plugin_entry<'a>(
    document: &'a mut DocumentMut,
    name: &str,
) -> Result<&'a mut dyn TableLike, String> {
    let plugins = document.entry("plugins").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let plugins = plugins
        .as_table_like_mut()
        .ok_or_else(|| "soll.toml: plugins is not a table".to_string())?;
    let section = plugins.entry(name).or_insert_with(|| {
        let mut table = Table::new();
        table.decor_mut().set_prefix("\n");
        Item::Table(table)
    });
    section
        .as_table_like_mut()
        .ok_or_else(|| format!("soll.toml: plugins.{name} is not a table"))
}

fn array_entry<'a>(section: &'a mut dyn TableLike, key: &str) -> Result<&'a mut Array, String> {
    let item = section
        .entry(key)
        .or_insert_with(|| Item::Value(Value::Array(Array::new())));
    if item.is_array_of_tables() {
        item.make_value();
    }
    item.as_array_mut()
        .ok_or_else(|| format!("soll.toml: {key} is not an array"))
}

fn merge_globs(
    document: &mut DocumentMut,
    setup: &GeneratedSetup,
    had_section: bool,
) -> Result<(), String> {
    if !had_section && setup.generated_files.is_empty() {
        return Ok(());
    }
    let section = plugin_entry(document, "generated")?;
    let globs = array_entry(section, "files")?;
    let multiline = is_multiline(globs);
    let present: Vec<String> = globs
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    for glob in &setup.generated_files {
        if !present.contains(glob) {
            push_entry(globs, Value::from(glob.as_str()), multiline);
        }
    }
    Ok(())
}

fn rule_of(value: &Value) -> Option<GeneratedSourceRule> {
    let table = value.as_inline_table()?;
    let output = table.get("output")?.as_str()?;
    let sources: Vec<&str> = table
        .get("sources")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    GeneratedSourceRule::new(output, &sources).ok()
}

fn rule_value(rule: &SuggestedRule) -> Result<Value, String> {
    let sources: Vec<String> = rule.sources.iter().map(|source| quoted(source)).collect();
    format!(
        "{{ output = {}, sources = [{}] }}",
        quoted(&rule.output),
        sources.join(", ")
    )
    .parse::<Value>()
    .map_err(|error| error.to_string())
}

fn merge_rules(
    document: &mut DocumentMut,
    setup: &GeneratedSetup,
    has_rules: bool,
) -> Result<(), String> {
    if !has_rules && setup.rules.is_empty() {
        return Ok(());
    }
    let section = plugin_entry(document, "generated-sources")?;
    let rules = array_entry(section, "rules")?;
    let mut outputs: Vec<String> = rules
        .iter()
        .filter_map(rule_of)
        .map(|rule| rule.output().to_string())
        .collect();
    let multiline = rules.is_empty() || is_multiline(rules);
    for detected in &setup.rules {
        if !outputs.contains(&detected.output) {
            push_entry(rules, rule_value(detected)?, multiline);
            outputs.push(detected.output.clone());
        }
    }
    Ok(())
}

/// Merges the diagnose result into an existing `soll.toml` and returns the new text.
///
/// The function replaces the values of the keys that `recommendation` writes and adds the keys
/// that the file lacks. It keeps every other section, key and comment of `existing`. Detected
/// globs and rules that the file lacks are appended to the generated-file sections. It removes
/// `resolve.tsconfig-paths`, which has no effect. An empty `existing` gives the text of a new file.
/// Returns an error text when `existing` or a generated-file section does not parse.
pub fn merge_into_existing(
    existing: &str,
    recommendation: &str,
    setup: &GeneratedSetup,
) -> Result<String, String> {
    let parsed: toml::Value =
        toml::from_str(existing).map_err(|error| format!("soll.toml: {error}"))?;
    let generated = plugin_section(&parsed, "generated");
    if let Some(section) = generated {
        section
            .clone()
            .try_into::<GeneratedConfig>()
            .map_err(|error| section_error("generated", &error.to_string()))?;
    }
    let sources = plugin_section(&parsed, "generated-sources");
    if let Some(section) = sources {
        GeneratedSourcesConfig::from_toml(section)
            .map_err(|error| section_error("generated-sources", &error))?;
    }
    let has_files = generated.is_some_and(|section| section.get("files").is_some());
    let has_rules = sources.is_some_and(|section| section.get("rules").is_some());

    let mut document: DocumentMut = existing
        .parse()
        .map_err(|error| format!("soll.toml: {error}"))?;
    let fresh: DocumentMut = recommendation
        .parse()
        .map_err(|error| format!("recommendation: {error}"))?;
    replace_scalars(document.as_table_mut(), fresh.as_table());
    remove_keys_without_effect(&mut document);
    merge_globs(&mut document, setup, has_files)?;
    merge_rules(&mut document, setup, has_rules)?;
    Ok(document.to_string())
}

fn remove_keys_without_effect(document: &mut DocumentMut) {
    if let Some(resolve) = document
        .get_mut("resolve")
        .and_then(Item::as_table_like_mut)
    {
        resolve.remove("tsconfig-paths");
    }
}

fn rules_of(document: &DocumentMut) -> Vec<GeneratedSourceRule> {
    document
        .get("plugins")
        .and_then(|plugins| plugins.get("generated-sources"))
        .and_then(|section| section.get("rules"))
        .and_then(Item::as_array)
        .map(|rules| rules.iter().filter_map(rule_of).collect())
        .unwrap_or_default()
}

fn globs_of(document: &DocumentMut) -> Vec<String> {
    document
        .get("plugins")
        .and_then(|plugins| plugins.get("generated"))
        .and_then(|section| section.get("files"))
        .and_then(Item::as_array)
        .map(|globs| {
            globs
                .iter()
                .filter_map(|glob| glob.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Lists what the merged `soll.toml` text leaves for the user to check, one line each.
///
/// A rule gives its count of resolved unresolved imports, or a line when no discovered file
/// matches it. A glob that no discovered file matches gives a line. A group of imports that no
/// rule covers gives a line. The lines go to stderr and never into the file.
/// Returns an error text when `merged` does not parse.
pub fn setup_notes(
    merged: &str,
    setup: &GeneratedSetup,
    files: &[String],
) -> Result<Vec<String>, String> {
    let document: DocumentMut = merged
        .parse()
        .map_err(|error| format!("soll.toml: {error}"))?;
    let rules = rules_of(&document);
    let mut notes = Vec::new();
    for rule in &rules {
        let imports = setup
            .rules
            .iter()
            .find(|detected| {
                detected.output == rule.output()
                    && detected
                        .sources
                        .iter()
                        .map(String::as_str)
                        .eq(rule.sources())
            })
            .map_or(0, |detected| detected.imports);
        if imports > 0 {
            notes.push(format!(
                "{imports} unresolved import(s) resolved by the rule {}",
                rule.output()
            ));
        } else if !rule.matches_any_source(files) {
            notes.push(format!("no file matches the rule {}", rule.output()));
        }
    }
    for glob in globs_of(&document) {
        if !glob_matches_any_file(&glob, files) {
            notes.push(format!("no file matches the glob {glob}"));
        }
    }
    for group in &setup.uncovered {
        let prefix = format!("{}/", group.directory);
        if !rules.iter().any(|rule| rule.output().starts_with(&prefix)) {
            notes.push(format!(
                "{} unresolved import(s) into the ignored directory {} have no consistent source pattern",
                group.imports, group.directory
            ));
        }
    }
    Ok(notes)
}
