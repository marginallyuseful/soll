/// How pytest puts test modules on `sys.path`. The default is `Prepend`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImportMode {
    #[default]
    Prepend,
    Append,
    Importlib,
}

/// The command-line options in `addopts` that change which files soll must treat as tests.
/// Soll reads only the options named in this struct and ignores all others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddOpts {
    pub plugins: Vec<String>,
    pub disabled_plugins: Vec<String>,
    pub import_mode: ImportMode,
    pub doctest_modules: bool,
    pub doctest_globs: Vec<String>,
    pub source_checkers: bool,
    pub confcutdir: Option<String>,
    pub rootdir: Option<String>,
    pub config_file: Option<String>,
}

const SOURCE_CHECKER_FLAGS: [&str; 6] = [
    "--mypy", "--ruff", "--flake8", "--pylint", "--black", "--isort",
];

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

impl AddOpts {
    pub(crate) fn from_args(args: &[String]) -> Self {
        let mut opts = AddOpts::default();
        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            let next = args.get(index + 1);
            index += 1;
            if let Some((value, used)) = short_value(arg, "-p", next) {
                index += used;
                match value.strip_prefix("no:") {
                    Some(name) => opts.disabled_plugins.push(name.to_string()),
                    None => opts.plugins.push(value),
                }
            } else if let Some((value, used)) = short_value(arg, "-c", next) {
                index += used;
                opts.config_file = Some(value);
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
            } else if let Some((value, used)) = long_value(arg, "--confcutdir", next) {
                index += used;
                opts.confcutdir = Some(value);
            } else if let Some((value, used)) = long_value(arg, "--rootdir", next) {
                index += used;
                opts.rootdir = Some(value);
            } else if arg == "--doctest-modules" {
                opts.doctest_modules = true;
            } else if SOURCE_CHECKER_FLAGS.contains(&arg) {
                opts.source_checkers = true;
            }
        }
        opts
    }
}
