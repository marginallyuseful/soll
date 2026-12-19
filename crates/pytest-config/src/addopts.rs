use crate::options::{
    CORE_LONG_OPTIONS, CORE_OPTIONAL_VALUE_OPTIONS, CORE_VALUE_OPTIONS, SHORT_FLAGS,
    SHORT_VALUE_OPTIONS,
};

/// How pytest puts test modules on `sys.path`. The default is `Prepend`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImportMode {
    #[default]
    Prepend,
    Append,
    Importlib,
}

/// The command-line options in `addopts` that change which files soll must treat as tests.
/// Soll reads only the options named in this struct. It lists each unknown long option, because a plugin can add collectors.
/// A word that is no option and no option value is an initial path, as it is for pytest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddOpts {
    pub plugins: Vec<String>,
    pub disabled_plugins: Vec<String>,
    pub import_mode: ImportMode,
    pub doctest_modules: bool,
    pub doctest_globs: Vec<String>,
    pub source_checkers: bool,
    pub flake8: bool,
    /// Names of the enabled checker plugins, such as "flake8" or "mypy".
    pub checkers: Vec<String>,
    pub pyargs: bool,
    pub collect_in_virtualenv: bool,
    pub overrides: Vec<(String, String)>,
    pub argument_files: Vec<String>,
    pub unknown_options: Vec<String>,
    pub initial_paths: Vec<String>,
    /// Words after an unknown option, up to the next option. Each one is a value or a path, so soll reads both.
    pub uncertain_paths: Vec<String>,
}

const SOURCE_CHECKER_FLAGS: [&str; 14] = [
    "--mypy",
    "--ruff",
    "--flake8",
    "--pylint",
    "--black",
    "--isort",
    "--pycodestyle",
    "--flakes",
    "--pydocstyle",
    "--mccabe",
    "--pep8",
    "--mypy-ignore-missing-imports",
    "--mypy-no-status-check",
    "--mypy-xfail",
];

const SOURCE_CHECKER_VALUE_OPTIONS: [&str; 2] = ["--mypy-config-file", "--mypy-report-style"];

const CHECKER_CONFIG_FILES: [(&str, &[&str]); 6] = [
    ("flake8", &[".flake8"]),
    ("mypy", &["mypy.ini", ".mypy.ini"]),
    ("ruff", &["ruff.toml", ".ruff.toml"]),
    (
        "pylint",
        &[".pylintrc", "pylintrc", "pylintrc.toml", ".pylintrc.toml"],
    ),
    ("isort", &[".isort.cfg", ".editorconfig"]),
    (
        "pydocstyle",
        &[
            ".pydocstyle",
            ".pydocstyle.ini",
            ".pydocstylerc",
            ".pydocstylerc.ini",
            ".pep257",
        ],
    ),
];

enum Following {
    Nothing,
    Value,
    Unknown,
}

fn long_value(arg: &str, name: &str, next: Option<&String>) -> Option<(String, usize)> {
    if arg == name {
        return next.map(|value| (value.clone(), 1));
    }
    arg.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('='))
        .map(|value| (value.to_string(), 0))
}

fn short_value(arg: &str, flag: &str, next: Option<&String>) -> Option<(String, usize)> {
    if arg == flag {
        return next.map(|value| (value.clone(), 1));
    }
    arg.strip_prefix(flag)
        .filter(|rest| !rest.is_empty() && !arg.starts_with("--"))
        .map(|value| (value.to_string(), 0))
}

fn override_value(arg: &str, next: Option<&String>) -> Option<(String, usize)> {
    long_value(arg, "--override-ini", next).or_else(|| {
        short_value(arg, "-o", next).map(|(value, used)| match value.strip_prefix('=') {
            Some(rest) if used == 0 => (rest.to_string(), used),
            _ => (value, used),
        })
    })
}

fn unknown_long_option(arg: &str) -> Option<&str> {
    let name = arg.split('=').next().unwrap_or(arg);
    (name.starts_with("--") && name.len() > 2 && !CORE_LONG_OPTIONS.contains(&name)).then_some(name)
}

fn is_option(arg: &str) -> bool {
    arg.starts_with('-') && arg.len() > 1
}

fn following_word(arg: &str) -> Following {
    if arg.starts_with("--") {
        return if arg.len() == 2 || arg.contains('=') {
            Following::Nothing
        } else if CORE_VALUE_OPTIONS.contains(&arg) {
            Following::Value
        } else if CORE_OPTIONAL_VALUE_OPTIONS.contains(&arg) || !CORE_LONG_OPTIONS.contains(&arg) {
            Following::Unknown
        } else {
            Following::Nothing
        };
    }
    let letters: Vec<char> = arg.chars().skip(1).collect();
    for (offset, letter) in letters.iter().enumerate() {
        if SHORT_FLAGS.contains(letter) {
            continue;
        }
        if SHORT_VALUE_OPTIONS.contains(letter) {
            return if offset + 1 < letters.len() {
                Following::Nothing
            } else {
                Following::Value
            };
        }
        return Following::Unknown;
    }
    Following::Nothing
}

fn source_checker_value(arg: &str, next: Option<&String>) -> Option<usize> {
    SOURCE_CHECKER_VALUE_OPTIONS
        .iter()
        .find_map(|name| long_value(arg, name, next))
        .map(|(_, used)| used)
}

impl AddOpts {
    /// Returns the config file names that the enabled checkers read, besides the pytest config names.
    pub fn checker_config_files(&self) -> Vec<&'static str> {
        CHECKER_CONFIG_FILES
            .iter()
            .filter(|(checker, _)| self.checkers.iter().any(|known| known == checker))
            .flat_map(|(_, names)| names.iter().copied())
            .collect()
    }

    fn record_checker(&mut self, flag: &str) {
        self.source_checkers = true;
        let name = flag
            .trim_start_matches("--")
            .split('-')
            .next()
            .unwrap_or_default();
        if !self.checkers.iter().any(|known| known == name) {
            self.checkers.push(name.to_string());
        }
    }

    pub(crate) fn from_args(args: &[String]) -> Self {
        let mut opts = AddOpts {
            argument_files: args
                .iter()
                .filter_map(|arg| arg.strip_prefix('@'))
                .map(str::to_string)
                .collect(),
            ..AddOpts::default()
        };
        let mut index = 0;
        let mut after_unknown_option = false;
        while index < args.len() {
            let arg = args[index].as_str();
            let next = args.get(index + 1);
            index += 1;
            let uncertain = std::mem::take(&mut after_unknown_option);
            if let Some((value, used)) = short_value(arg, "-p", next) {
                index += used;
                let value = value.trim();
                match value.strip_prefix("no:") {
                    Some(name) => opts.disabled_plugins.push(name.to_string()),
                    None => opts.plugins.push(value.to_string()),
                }
            } else if let Some((value, used)) = long_value(arg, "--import-mode", next) {
                index += used;
                opts.import_mode = match value.as_str() {
                    "append" => ImportMode::Append,
                    "importlib" => ImportMode::Importlib,
                    _ => ImportMode::Prepend,
                };
            } else if let Some((value, used)) = long_value(arg, "--doctest-glob", next) {
                index += used;
                opts.doctest_globs.push(value);
            } else if let Some((value, used)) = override_value(arg, next) {
                index += used;
                if let Some((key, text)) = value.split_once('=') {
                    opts.overrides.push((key.to_string(), text.to_string()));
                }
            } else if arg == "--doctest-modules" {
                opts.doctest_modules = true;
            } else if arg == "--pyargs" {
                opts.pyargs = true;
            } else if arg == "--collect-in-virtualenv" {
                opts.collect_in_virtualenv = true;
            } else if let Some(used) = source_checker_value(arg, next) {
                index += used;
                opts.record_checker(arg);
            } else if SOURCE_CHECKER_FLAGS.contains(&arg) {
                opts.record_checker(arg);
                opts.flake8 |= arg == "--flake8";
            } else if is_option(arg) {
                if let Some(name) = unknown_long_option(arg) {
                    if !opts.unknown_options.iter().any(|known| known == name) {
                        opts.unknown_options.push(name.to_string());
                    }
                }
                match following_word(arg) {
                    Following::Nothing => {}
                    Following::Value => {
                        index += usize::from(next.is_some_and(|word| !is_option(word)))
                    }
                    Following::Unknown => after_unknown_option = true,
                }
            } else if !arg.starts_with('@') {
                let words = if uncertain {
                    &mut opts.uncertain_paths
                } else {
                    &mut opts.initial_paths
                };
                words.push(arg.to_string());
                after_unknown_option = uncertain;
            }
        }
        opts
    }
}
