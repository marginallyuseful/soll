//! The one classifier of `pytest11` entry-point declarations.
//!
//! The entry-point reader and the change detector both use it, so a form that soll can see
//! but cannot resolve to modules always counts as unread.

use crate::ini;
use crate::paths::{file_name, join_normalized, parent};
use toml::{Table, Value};

const GROUP: &str = "pytest11";
const PYPROJECT: &str = "pyproject.toml";
const SETUP_CFG: &str = "setup.cfg";
const SETUP_SCRIPT: &str = "setup.py";
const MANIFESTS: [&str; 3] = [PYPROJECT, SETUP_CFG, SETUP_SCRIPT];
const READ_TABLES: [&[&str]; 3] = [
    &["project", "entry-points"],
    &["tool", "poetry", "plugins"],
    &["tool", "flit", "entrypoints"],
];
const DYNAMIC_FIELD: &str = "entry-points";
const SETUP_CFG_ENTRY_POINTS_KEY: &str = "entry_points";
const SETUP_CFG_FILE_PREFIX: &str = "file:";

/// The `pytest11` declarations of one manifest text.
/// `modules` holds the plugin modules that soll reads. `unread` holds the reason when a flagged
/// declaration does not resolve to modules. `references` holds the files that such a declaration names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryPointDeclarations {
    pub modules: Vec<String>,
    pub unread: Option<String>,
    pub references: Vec<String>,
    flagged: bool,
    read_declarations: usize,
}

impl EntryPointDeclarations {
    /// Tells if the text can declare `pytest11` entry points, read or not.
    pub fn can_declare(&self) -> bool {
        self.flagged
    }

    fn unread(reason: impl Into<String>) -> Self {
        Self {
            unread: Some(reason.into()),
            flagged: true,
            ..Self::default()
        }
    }

    fn flag_unread(&mut self, reason: impl Into<String>) {
        self.flagged = true;
        self.unread.get_or_insert_with(|| reason.into());
    }
}

/// Tells if the file is a `pyproject.toml`, `setup.cfg` or `setup.py` that can declare entry points.
pub fn is_entry_point_manifest(path: &str) -> bool {
    MANIFESTS.contains(&file_name(path))
}

/// Classifies the `pytest11` declarations in the text of the root-relative manifest `path`.
/// A text that soll cannot parse, or a form that it does not read, is flagged and unread.
/// Each `pytest11` in the text that no read table accounts for flags the file as unread.
pub fn classify_entry_points(path: &str, text: &str) -> EntryPointDeclarations {
    let directory = parent(path);
    let mut declarations = match file_name(path) {
        PYPROJECT => pyproject(directory, text),
        SETUP_CFG => setup_cfg(directory, text),
        SETUP_SCRIPT => setup_script(text),
        _ => return EntryPointDeclarations::default(),
    };
    if text.to_ascii_lowercase().matches(GROUP).count() > declarations.read_declarations {
        declarations.flag_unread(format!("{GROUP} is named outside a table that soll reads"));
    }
    declarations
}

fn pyproject(directory: &str, text: &str) -> EntryPointDeclarations {
    let Ok(document) = text.parse::<Table>() else {
        return EntryPointDeclarations::unread(format!(
            "{PYPROJECT} does not parse, so its {GROUP} entry points are not read"
        ));
    };
    let mut declarations = EntryPointDeclarations::default();
    let mut read_groups = 0;
    for table in READ_TABLES {
        let Some(group) = nested(&document, table)
            .and_then(Value::as_table)
            .and_then(|groups| groups.get(GROUP))
        else {
            continue;
        };
        read_groups += 1;
        declarations.flagged = true;
        match group_modules(group) {
            Ok(modules) => declarations.modules.extend(modules),
            Err(reason) => declarations.flag_unread(reason),
        }
    }
    declarations.read_declarations = read_groups;
    if group_keys(&document) > read_groups {
        declarations.flag_unread(format!("a {GROUP} key outside a table that soll reads"));
    }
    if has_dynamic_entry_points(&document) {
        declarations.flag_unread(format!("dynamic entry-points in {PYPROJECT} are not read"));
        declarations.references = dynamic_entry_point_files(&document)
            .into_iter()
            .filter_map(|file| join_normalized(directory, &file))
            .collect();
    }
    declarations
}

fn nested<'a>(document: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    rest.iter().try_fold(document.get(*first)?, |value, key| {
        value.as_table()?.get(*key)
    })
}

fn group_modules(group: &Value) -> Result<Vec<String>, String> {
    let entries = group
        .as_table()
        .ok_or("pytest11 entry points must be a table")?;
    entries
        .iter()
        .map(|(name, value)| {
            value
                .as_str()
                .map(module_of)
                .ok_or_else(|| format!("entry point {name:?} must be a string"))
        })
        .collect()
}

fn module_of(target: &str) -> String {
    let module = target.split(':').next().unwrap_or(target);
    let module = module.split('[').next().unwrap_or(module);
    module.trim().to_string()
}

fn group_keys(table: &Table) -> usize {
    table
        .iter()
        .map(|(key, value)| usize::from(key == GROUP) + value_group_keys(value))
        .sum()
}

fn value_group_keys(value: &Value) -> usize {
    match value {
        Value::Table(table) => group_keys(table),
        Value::Array(values) => values.iter().map(value_group_keys).sum(),
        _ => 0,
    }
}

fn has_dynamic_entry_points(document: &Table) -> bool {
    nested(document, &["project", "dynamic"])
        .and_then(Value::as_array)
        .is_some_and(|fields| {
            fields
                .iter()
                .any(|field| field.as_str() == Some(DYNAMIC_FIELD))
        })
}

fn dynamic_entry_point_files(document: &Table) -> Vec<String> {
    match nested(
        document,
        &["tool", "setuptools", "dynamic", DYNAMIC_FIELD, "file"],
    ) {
        Some(Value::String(file)) => vec![file.clone()],
        Some(Value::Array(files)) => files
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn setup_cfg(directory: &str, text: &str) -> EntryPointDeclarations {
    let Ok(parsed) = ini::parse(text) else {
        return EntryPointDeclarations::unread(format!(
            "{SETUP_CFG} does not parse, so its {GROUP} entry points are not read"
        ));
    };
    let mut declarations = EntryPointDeclarations::default();
    if let Some((key, value)) = parsed
        .section("options.entry_points")
        .and_then(|section| section.entry_ignoring_case(GROUP))
    {
        declarations.flagged = true;
        if key != GROUP {
            declarations.flag_unread(format!("pytest reads only the key {GROUP}, not {key}"));
            return declarations;
        }
        declarations.read_declarations = 1;
        match setup_cfg_group_modules(value) {
            Ok(modules) => declarations.modules = modules,
            Err(reason) => declarations.flag_unread(reason),
        }
    }
    if let Some(value) = parsed
        .section("options")
        .and_then(|section| section.value_ignoring_case(SETUP_CFG_ENTRY_POINTS_KEY))
    {
        declarations.flag_unread(format!(
            "{SETUP_CFG_ENTRY_POINTS_KEY} in [options] of {SETUP_CFG} is not read"
        ));
        declarations.references = referenced_files(value)
            .filter_map(|file| join_normalized(directory, file))
            .collect();
    }
    declarations
}

fn setup_cfg_group_modules(value: &str) -> Result<Vec<String>, String> {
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

fn referenced_files(value: &str) -> impl Iterator<Item = &str> {
    value
        .trim()
        .strip_prefix(SETUP_CFG_FILE_PREFIX)
        .into_iter()
        .flat_map(|files| files.split(','))
        .map(str::trim)
        .filter(|file| !file.is_empty())
}

fn setup_script(text: &str) -> EntryPointDeclarations {
    if text.contains(GROUP) || text.contains(SETUP_CFG_ENTRY_POINTS_KEY) {
        EntryPointDeclarations::unread(format!(
            "{GROUP} entry points in {SETUP_SCRIPT} are not read"
        ))
    } else {
        EntryPointDeclarations::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modules(path: &str, text: &str) -> Vec<String> {
        let declarations = classify_entry_points(path, text);
        assert_eq!(declarations.unread, None, "{path}: {text}");
        assert!(declarations.can_declare(), "{path}: {text}");
        declarations.modules
    }

    fn unread(path: &str, text: &str) -> EntryPointDeclarations {
        let declarations = classify_entry_points(path, text);
        assert!(declarations.unread.is_some(), "{path}: {text}");
        assert!(declarations.can_declare(), "{path}: {text}");
        declarations
    }

    #[test]
    fn read_tables_resolve_to_modules() {
        let read = [
            (
                "pyproject.toml",
                "[project.entry-points.pytest11]\nx = \"a.b:hook\"\n",
            ),
            (
                "pyproject.toml",
                "[project.entry-points]\npytest11 = { x = \"a.b\" }\n",
            ),
            (
                "pyproject.toml",
                "[tool.poetry.plugins.\"pytest11\"]\nx = \"a.b\"\n",
            ),
            (
                "pyproject.toml",
                "[tool.flit.entrypoints.pytest11]\nx = \"a.b\"\n",
            ),
            (
                "setup.cfg",
                "[options.entry_points]\npytest11 =\n    x = a.b\n",
            ),
        ];
        for (path, text) in read {
            assert_eq!(modules(path, text), ["a.b"], "{path}: {text}");
        }
    }

    #[test]
    fn setup_cfg_entry_points_file_is_unread_and_references_the_file() {
        let declarations = unread(
            "plugins/p/setup.cfg",
            "[options]\nentry_points = file: ep.cfg, ../shared/more.cfg\n",
        );

        assert_eq!(
            declarations.references,
            ["plugins/p/ep.cfg", "plugins/shared/more.cfg"]
        );
    }

    #[test]
    fn pyproject_dynamic_entry_points_are_unread_and_reference_their_files() {
        let declarations = unread(
            "plugins/p/pyproject.toml",
            "[project]\nname = \"p\"\ndynamic = [\"entry-points\"]\n\n[tool.setuptools.dynamic]\nentry-points = { file = [\"ep.cfg\"] }\n",
        );

        assert_eq!(declarations.references, ["plugins/p/ep.cfg"]);
    }

    #[test]
    fn forms_that_soll_does_not_read_are_unread() {
        let forms = [
            ("pyproject.toml", "[project\n"),
            ("pyproject.toml", "[project.entry-points.pytest11]\nx = 3\n"),
            (
                "pyproject.toml",
                "[tool.other.plugins.pytest11]\nx = \"a\"\n",
            ),
            (
                "pyproject.toml",
                "[project]\ndynamic = [\"entry-points\"]\n",
            ),
            ("pyproject.toml", "# pytest11\n[project]\nname = \"p\"\n"),
            ("setup.cfg", "[options]\nentry_points = file: ep.cfg\n"),
            (
                "setup.cfg",
                "[options.entry_points]\npytest11 = file: ep.cfg\n",
            ),
            ("setup.cfg", "[metadata]\nname = p\n# pytest11\n"),
            (
                "setup.py",
                "setup(entry_points={\"pytest11\": [\"x = x\"]})\n",
            ),
            ("setup.py", "setup(entry_points=ENTRY_POINTS)\n"),
        ];
        for (path, text) in forms {
            unread(path, text);
        }
    }

    #[test]
    fn a_read_declaration_does_not_hide_a_second_pytest11() {
        let forms = [
            (
                "setup.cfg",
                "[options.entry_points]\npytest11 =\n    x = a.b\n\n[entry_points]\npytest11 =\n    y = c.d\n",
            ),
            (
                "setup.cfg",
                "[options.entry_points]\npytest11 =\n    x = a.b\n\n[metadata]\n# pytest11\n",
            ),
            (
                "pyproject.toml",
                "[project.entry-points.pytest11]\nx = \"a.b\"\n\n[tool.other]\ngroup = \"pytest11\"\n",
            ),
            (
                "pyproject.toml",
                "[project.entry-points.pytest11]\nx = \"a.b\"\n\n[tool.other.plugins.pytest11]\ny = \"c.d\"\n",
            ),
            (
                "pyproject.toml",
                "[project.entry-points.pytest11]\nx = \"a.b\"\n\n# pytest11\n",
            ),
            (
                "setup.py",
                "setup(entry_points={\"pytest11\": [\"x = a\"], \"other\": [\"pytest11 = b\"]})\n",
            ),
        ];
        for (path, text) in forms {
            unread(path, text);
        }
    }

    #[test]
    fn a_pytest11_key_in_another_spelling_is_unread() {
        let forms = [
            (
                "setup.cfg",
                "[options.entry_points]\nPYTEST11 =\n    a = a.plugin\n\n[entry_points]\npytest11 =\n    b = b.plugin\n",
            ),
            (
                "setup.cfg",
                "[options.entry_points]\nPytest11 =\n    x = a.b\n",
            ),
            (
                "pyproject.toml",
                "[project.entry-points.PYTEST11]\nx = \"a.b\"\n",
            ),
        ];
        for (path, text) in forms {
            unread(path, text);
        }
    }

    #[test]
    fn a_pytest11_key_written_with_an_escape_is_read() {
        let text = "[tool.flit.entrypoints.\"\\u0070ytest11\"]\nx = \"a.b\"\n";

        assert_eq!(modules("pyproject.toml", text), ["a.b"]);
    }

    #[test]
    fn a_second_pytest11_keeps_the_modules_of_the_read_declaration() {
        let declarations = unread(
            "setup.cfg",
            "[options.entry_points]\npytest11 =\n    x = a.b\n\n[entry_points]\npytest11 =\n    y = c.d\n",
        );

        assert_eq!(declarations.modules, ["a.b"]);
    }

    #[test]
    fn several_read_declarations_are_not_flagged_as_unread() {
        let read = "[project.entry-points.pytest11]\nx = \"a.b\"\n\n[tool.poetry.plugins.pytest11]\ny = \"c.d\"\n\n[tool.flit.entrypoints.pytest11]\nz = \"e.f\"\n";

        assert_eq!(modules("pyproject.toml", read), ["a.b", "c.d", "e.f"]);
    }

    #[test]
    fn texts_without_a_declaration_are_not_flagged() {
        let other = [
            ("pyproject.toml", "[project]\nname = \"p\"\n"),
            (
                "pyproject.toml",
                "[project.entry-points.console_scripts]\np = \"p:main\"\n",
            ),
            ("setup.cfg", "[metadata]\nname = p\n"),
            ("setup.py", "setup(name=\"p\")\n"),
            ("ep.cfg", "[pytest11]\nx = x\n"),
        ];
        for (path, text) in other {
            assert_eq!(
                classify_entry_points(path, text),
                EntryPointDeclarations::default(),
                "{path}: {text}"
            );
        }
    }
}
