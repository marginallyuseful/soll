use crate::ini;
use crate::paths::join;
use crate::settings::{RawValue, Settings};
use toml::{Table, Value};

/// Which kind of file holds a pytest configuration.
/// `RootOnly` marks a `pyproject.toml` without a pytest table, which pytest uses only to find the rootdir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigKind {
    PytestToml,
    DotPytestToml,
    PytestIni,
    DotPytestIni,
    PyprojectIniOptions,
    PyprojectNative,
    ToxIni,
    SetupCfg,
    RootOnly,
}

/// One pytest config file with its directory and parsed settings.
/// Paths are root-relative with forward slashes; the root directory is the empty string.
/// `parsed` is false when the file does not parse or its addopts name an option file. Soll then treats every file as a test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigFile {
    pub path: String,
    pub dir: String,
    pub kind: ConfigKind,
    pub settings: Settings,
    pub parsed: bool,
}

/// A problem soll found while reading a file. A config file that fails to parse always gets one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub reason: String,
}

pub(crate) const CONFIG_NAMES: [&str; 7] = [
    "pytest.toml",
    ".pytest.toml",
    "pytest.ini",
    ".pytest.ini",
    "pyproject.toml",
    "tox.ini",
    "setup.cfg",
];

fn toml_value(value: &Value) -> RawValue {
    match value {
        Value::String(text) => RawValue::Text(text.clone()),
        Value::Array(items) => RawValue::List(
            items
                .iter()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect(),
        ),
        other => RawValue::Text(other.to_string()),
    }
}

fn toml_entries(table: &Table) -> Vec<(String, RawValue)> {
    table
        .iter()
        .map(|(key, value)| (key.clone(), toml_value(value)))
        .collect()
}

fn ini_entries(entries: &[(String, String)]) -> Vec<(String, RawValue)> {
    entries
        .iter()
        .map(|(key, value)| (key.clone(), RawValue::Text(value.clone())))
        .collect()
}

struct Loader<'a> {
    dir: &'a str,
    path: String,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Loader<'_> {
    fn report(&mut self, reason: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            file: self.path.clone(),
            reason: reason.into(),
        });
    }

    fn config(&mut self, kind: ConfigKind, entries: &[(String, RawValue)]) -> Option<ConfigFile> {
        let settings = Settings::from_entries(entries, &self.path, self.diagnostics);
        for name in &settings.addopts.unknown_options {
            self.report(format!(
                "addopts: soll does not know the option {name}, a plugin can make it collect more files"
            ));
        }
        for name in &settings.addopts.argument_files {
            self.report(format!(
                "addopts: soll does not read the option file @{name}"
            ));
        }
        let parsed = settings.addopts.argument_files.is_empty();
        Some(ConfigFile {
            path: self.path.clone(),
            dir: self.dir.to_string(),
            kind,
            settings,
            parsed,
        })
    }

    fn unparsed(&mut self, kind: ConfigKind) -> Option<ConfigFile> {
        let mut config = self.config(kind, &[])?;
        config.parsed = false;
        Some(config)
    }

    fn dedicated_ini(&mut self, kind: ConfigKind, text: &str) -> Option<ConfigFile> {
        match ini::parse(text) {
            Ok(parsed) => {
                let entries = parsed
                    .section("pytest")
                    .map(|section| ini_entries(&section.entries))
                    .unwrap_or_default();
                self.config(kind, &entries)
            }
            Err(reason) => {
                self.report(reason);
                self.unparsed(kind)
            }
        }
    }

    fn sectioned_ini(&mut self, kind: ConfigKind, text: &str, section: &str) -> Option<ConfigFile> {
        match ini::parse(text) {
            Ok(parsed) => match parsed.section(section) {
                Some(found) => self.config(kind, &ini_entries(&found.entries)),
                None => {
                    if kind == ConfigKind::SetupCfg && parsed.section("pytest").is_some() {
                        self.report("a [pytest] section is not supported here, use [tool:pytest]");
                    }
                    None
                }
            },
            Err(reason) => {
                self.report(reason);
                if text.contains(&format!("[{section}]")) {
                    self.unparsed(kind)
                } else {
                    None
                }
            }
        }
    }

    fn dedicated_toml(&mut self, kind: ConfigKind, text: &str) -> Option<ConfigFile> {
        match text.parse::<Table>() {
            Ok(document) => match document.get("pytest").and_then(Value::as_table) {
                Some(table) => self.config(kind, &toml_entries(table)),
                None => {
                    if document.values().any(|value| !value.is_table()) {
                        self.report("pytest options must be under a [pytest] table");
                    }
                    self.config(kind, &[])
                }
            },
            Err(error) => {
                self.report(error.message().to_string());
                self.unparsed(kind)
            }
        }
    }

    fn pyproject(&mut self, text: &str) -> Option<ConfigFile> {
        let document = match text.parse::<Table>() {
            Ok(document) => document,
            Err(error) => {
                self.report(error.message().to_string());
                if !text.contains("[tool.pytest") {
                    return None;
                }
                let kind = if text.contains("ini_options") {
                    ConfigKind::PyprojectIniOptions
                } else {
                    ConfigKind::PyprojectNative
                };
                return self.unparsed(kind);
            }
        };
        let tool_pytest = document
            .get("tool")
            .and_then(Value::as_table)
            .and_then(|tool| tool.get("pytest"))
            .and_then(Value::as_table);
        let Some(table) = tool_pytest else {
            return self.config(ConfigKind::RootOnly, &[]);
        };
        let native: Table = table
            .iter()
            .filter(|(key, _)| key.as_str() != "ini_options")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let ini_options = table.get("ini_options").and_then(Value::as_table);
        if !native.is_empty() && ini_options.is_some() {
            self.report("cannot use both [tool.pytest] and [tool.pytest.ini_options]");
        }
        match (ini_options, native.is_empty()) {
            (Some(options), _) => {
                self.config(ConfigKind::PyprojectIniOptions, &toml_entries(options))
            }
            (None, false) => self.config(ConfigKind::PyprojectNative, &toml_entries(&native)),
            (None, true) => self.config(ConfigKind::RootOnly, &[]),
        }
    }
}

pub(crate) fn load(
    dir: &str,
    name: &str,
    text: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ConfigFile> {
    let mut loader = Loader {
        dir,
        path: join(dir, name),
        diagnostics,
    };
    match name {
        "pytest.toml" => loader.dedicated_toml(ConfigKind::PytestToml, text),
        ".pytest.toml" => loader.dedicated_toml(ConfigKind::DotPytestToml, text),
        "pytest.ini" => loader.dedicated_ini(ConfigKind::PytestIni, text),
        ".pytest.ini" => loader.dedicated_ini(ConfigKind::DotPytestIni, text),
        "pyproject.toml" => loader.pyproject(text),
        "tox.ini" => loader.sectioned_ini(ConfigKind::ToxIni, text, "pytest"),
        "setup.cfg" => loader.sectioned_ini(ConfigKind::SetupCfg, text, "tool:pytest"),
        _ => None,
    }
}

const ENTRY_POINT_TABLES: [&[&str]; 2] =
    [&["project", "entry-points"], &["tool", "poetry", "plugins"]];

fn module_of(target: &str) -> String {
    let module = target.split(':').next().unwrap_or(target);
    let module = module.split('[').next().unwrap_or(module);
    module.trim().to_string()
}

fn nested<'a>(document: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    rest.iter().try_fold(document.get(*first)?, |value, key| {
        value.as_table()?.get(*key)
    })
}

pub(crate) fn entry_point_modules(document: &Table) -> Result<Vec<String>, String> {
    let mut modules = Vec::new();
    for path in ENTRY_POINT_TABLES {
        let Some(group) = nested(document, path)
            .and_then(Value::as_table)
            .and_then(|groups| groups.get("pytest11"))
        else {
            continue;
        };
        let entries = group
            .as_table()
            .ok_or("pytest11 entry points must be a table")?;
        for (name, value) in entries {
            let target = value
                .as_str()
                .ok_or_else(|| format!("entry point {name:?} must be a string"))?;
            modules.push(module_of(target));
        }
    }
    Ok(modules)
}

pub(crate) fn setup_cfg_entry_point_modules(text: &str) -> Result<Vec<String>, String> {
    let parsed = ini::parse(text)?;
    let Some(value) = parsed
        .section("options.entry_points")
        .and_then(|section| section.value("pytest11"))
    else {
        return Ok(Vec::new());
    };
    value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.split_once('=')
                .map(|(_, target)| module_of(target))
                .ok_or_else(|| format!("entry point {line:?} must be written as name = module"))
        })
        .collect()
}
