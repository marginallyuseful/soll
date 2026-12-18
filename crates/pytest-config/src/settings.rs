use crate::addopts::AddOpts;
use crate::config::Diagnostic;
use crate::words;

pub(crate) enum RawValue {
    Text(String),
    List(Vec<String>),
}

/// The pytest keys soll reads from one config file, with pytest's defaults for absent keys.
/// Paths in `testpaths` and `pythonpath` are relative to the config file directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub testpaths: Vec<String>,
    pub python_files: Vec<String>,
    pub norecursedirs: Vec<String>,
    pub pythonpath: Vec<String>,
    pub confcutdir: Option<String>,
    pub addopts: AddOpts,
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
            confcutdir: None,
            addopts: AddOpts::default(),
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

impl Settings {
    pub(crate) fn from_entries(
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
        if let Some(words) = read("confcutdir") {
            settings.confcutdir = words.into_iter().next();
        }
        if let Some(words) = read("addopts") {
            settings.addopts = AddOpts::from_args(&words);
        }
        settings
    }
}
