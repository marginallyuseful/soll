use crate::addopts::AddOpts;
use crate::config::Diagnostic;
use crate::words;

#[derive(Clone)]
pub(crate) enum RawValue {
    Text(String),
    List(Vec<String>),
}

/// The pytest keys soll reads from one config file, with pytest's defaults for absent keys.
/// Paths in `testpaths` and `pythonpath` are relative to the config file directory.
/// `override_variant` has the values after the `-o` options of addopts, which pytest 9.2 applies and 8.4 ignores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub testpaths: Vec<String>,
    pub python_files: Vec<String>,
    pub norecursedirs: Vec<String>,
    pub pythonpath: Vec<String>,
    pub flake8_extensions: Vec<String>,
    pub addopts: AddOpts,
    pub override_variant: Option<Box<Settings>>,
}

impl Default for Settings {
    fn default() -> Self {
        let owned = |items: &[&str]| items.iter().map(|item| item.to_string()).collect();
        Settings {
            testpaths: Vec::new(),
            python_files: owned(&["test_*.py", "*_test.py"]),
            norecursedirs: owned(&[
                "*.egg",
                ".*",
                "_darcs",
                "build",
                "CVS",
                "dist",
                "node_modules",
                "venv",
                "{arch}",
            ]),
            pythonpath: Vec::new(),
            flake8_extensions: owned(&[".py"]),
            addopts: AddOpts::default(),
            override_variant: None,
        }
    }
}

fn words_of(
    entries: &[(String, RawValue)],
    key: &str,
    file: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Vec<String>> {
    let (_, value) = entries.iter().find(|(name, _)| name == key)?;
    match value {
        RawValue::List(items) => Some(items.clone()),
        RawValue::Text(text) => Some(words::split(text).unwrap_or_else(|reason| {
            diagnostics.push(Diagnostic {
                file: file.to_string(),
                reason: format!("{key}: {reason}"),
            });
            Vec::new()
        })),
    }
}

fn with_overrides(
    entries: &[(String, RawValue)],
    overrides: &[(String, String)],
) -> Vec<(String, RawValue)> {
    let mut merged = entries.to_vec();
    for (key, value) in overrides.iter().filter(|(key, _)| key != "addopts") {
        let value = RawValue::Text(value.clone());
        match merged.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => entry.1 = value,
            None => merged.push((key.clone(), value)),
        }
    }
    merged
}

impl Settings {
    pub(crate) fn from_entries(
        entries: &[(String, RawValue)],
        file: &str,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        let mut settings = Settings::from_keys(entries, file, diagnostics);
        if settings
            .addopts
            .overrides
            .iter()
            .any(|(key, _)| key != "addopts")
        {
            let merged = with_overrides(entries, &settings.addopts.overrides);
            let mut found = Vec::new();
            let variant = Settings::from_keys(&merged, file, &mut found);
            for diagnostic in found {
                if !diagnostics.contains(&diagnostic) {
                    diagnostics.push(diagnostic);
                }
            }
            settings.override_variant = Some(Box::new(variant));
        }
        settings
    }

    fn from_keys(
        entries: &[(String, RawValue)],
        file: &str,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        let mut settings = Settings::default();
        let mut read = |key: &str| words_of(entries, key, file, diagnostics);
        if let Some(words) = read("testpaths") {
            settings.testpaths = words;
        }
        if let Some(words) = read("python_files") {
            settings.python_files = words;
        }
        if let Some(words) = read("norecursedirs") {
            settings.norecursedirs = words;
        }
        if let Some(words) = read("pythonpath") {
            settings.pythonpath = words;
        }
        if let Some(words) = read("flake8-extensions") {
            settings.flake8_extensions = words;
        }
        if let Some(words) = read("addopts") {
            settings.addopts = AddOpts::from_args(&words);
        }
        settings
    }
}
