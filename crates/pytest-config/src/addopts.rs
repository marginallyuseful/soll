use crate::options::CORE_LONG_OPTIONS;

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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddOpts {
    pub plugins: Vec<String>,
    pub disabled_plugins: Vec<String>,
    pub import_mode: ImportMode,
    pub doctest_modules: bool,
    pub doctest_globs: Vec<String>,
    pub source_checkers: bool,
    pub flake8: bool,
    pub pyargs: bool,
    pub collect_in_virtualenv: bool,
    pub overrides: Vec<(String, String)>,
    pub argument_files: Vec<String>,
    pub unknown_options: Vec<String>,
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

fn source_checker_value(arg: &str, next: Option<&String>) -> Option<usize> {
    SOURCE_CHECKER_VALUE_OPTIONS
        .iter()
        .find_map(|name| long_value(arg, name, next))
        .map(|(_, used)| used)
}

impl AddOpts {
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
        while index < args.len() {
            let arg = args[index].as_str();
            let next = args.get(index + 1);
            index += 1;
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
                opts.source_checkers = true;
            } else if SOURCE_CHECKER_FLAGS.contains(&arg) {
                opts.source_checkers = true;
                opts.flake8 |= arg == "--flake8";
            } else if let Some(name) = unknown_long_option(arg) {
                if !opts.unknown_options.iter().any(|known| known == name) {
                    opts.unknown_options.push(name.to_string());
                }
            }
        }
        opts
    }
}
