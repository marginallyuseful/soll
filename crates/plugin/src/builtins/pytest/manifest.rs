//! The Python manifest and environment files of decision D3 in the Python design brief.

use super::{ancestors, parent};

pub(super) const REQUIREMENTS_DIRECTORY: &str = "requirements";

enum ManifestPattern {
    Name(&'static str),
    PrefixAndSuffix(&'static str, &'static str),
    Suffix(&'static str),
    SuffixBelowRequirementsDirectory(&'static str),
}

const PYTHON_MANIFESTS: [ManifestPattern; 29] = [
    ManifestPattern::Name("pyproject.toml"),
    ManifestPattern::Name("setup.cfg"),
    ManifestPattern::Name("setup.py"),
    ManifestPattern::Name("hatch.toml"),
    ManifestPattern::PrefixAndSuffix("requirements", ".txt"),
    ManifestPattern::Suffix("-requirements.txt"),
    ManifestPattern::SuffixBelowRequirementsDirectory(".txt"),
    ManifestPattern::Name("requirements.in"),
    ManifestPattern::SuffixBelowRequirementsDirectory(".in"),
    ManifestPattern::PrefixAndSuffix("constraints", ".txt"),
    ManifestPattern::Name("uv.lock"),
    ManifestPattern::Name("poetry.lock"),
    ManifestPattern::Name("pdm.lock"),
    ManifestPattern::Name("Pipfile"),
    ManifestPattern::Name("Pipfile.lock"),
    ManifestPattern::Name("pylock.toml"),
    ManifestPattern::Name("pytest.toml"),
    ManifestPattern::Name(".pytest.toml"),
    ManifestPattern::Name("pytest.ini"),
    ManifestPattern::Name(".pytest.ini"),
    ManifestPattern::Name("tox.ini"),
    ManifestPattern::Name("environment.yml"),
    ManifestPattern::Name("environment.yaml"),
    ManifestPattern::Name("conda-lock.yml"),
    ManifestPattern::Name("pixi.toml"),
    ManifestPattern::Name("pixi.lock"),
    ManifestPattern::Name(".python-version"),
    ManifestPattern::Name(".tool-versions"),
    ManifestPattern::Name("mise.toml"),
];

impl ManifestPattern {
    fn matches(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        match self {
            Self::Name(expected) => name == *expected,
            Self::PrefixAndSuffix(prefix, suffix) => {
                name.len() >= prefix.len() + suffix.len()
                    && name.starts_with(prefix)
                    && name.ends_with(suffix)
            }
            Self::Suffix(suffix) => name.ends_with(suffix),
            Self::SuffixBelowRequirementsDirectory(suffix) => {
                name.ends_with(suffix) && is_below_a_requirements_directory(path)
            }
        }
    }
}

fn is_below_a_requirements_directory(path: &str) -> bool {
    ancestors(parent(path))
        .any(|directory| directory.rsplit('/').next() == Some(REQUIREMENTS_DIRECTORY))
}

const ENTRY_POINT_GROUP: &str = "pytest11";
const PYPROJECT: &str = "pyproject.toml";
const ENTRY_POINT_MANIFESTS: [&str; 3] = [PYPROJECT, "setup.cfg", "setup.py"];

/// Tells if the file can declare the `pytest11` entry points of an installed distribution.
pub(super) fn is_entry_point_manifest(path: &str) -> bool {
    ENTRY_POINT_MANIFESTS.contains(&path.rsplit('/').next().unwrap_or(path))
}

/// Tells if a text of an entry-point manifest can declare `pytest11` entry points.
/// A text that names the group, a TOML key with the group name, and a `pyproject.toml` that soll cannot parse count.
pub(super) fn can_declare_entry_points(path: &str, text: &str) -> bool {
    text.contains(ENTRY_POINT_GROUP)
        || (path.rsplit('/').next() == Some(PYPROJECT)
            && text
                .parse::<toml::Table>()
                .map_or(true, |document| has_entry_point_key(&document)))
}

fn has_entry_point_key(table: &toml::Table) -> bool {
    table
        .iter()
        .any(|(key, value)| key == ENTRY_POINT_GROUP || value_has_entry_point_key(value))
}

fn value_has_entry_point_key(value: &toml::Value) -> bool {
    match value {
        toml::Value::Table(table) => has_entry_point_key(table),
        toml::Value::Array(values) => values.iter().any(value_has_entry_point_key),
        _ => false,
    }
}

/// Tells if a change to the file can change the Python environment of the tests near it.
/// No import edge points to these files, so the projection runs all tests of the project.
pub(super) fn is_python_manifest(path: &str) -> bool {
    PYTHON_MANIFESTS.iter().any(|pattern| pattern.matches(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFESTS: [&str; 40] = [
        "pyproject.toml",
        "setup.cfg",
        "setup.py",
        "hatch.toml",
        "requirements.txt",
        "requirements-dev.txt",
        "requirements_test.txt",
        "test-requirements.txt",
        "dev-requirements.txt",
        "requirements/base.txt",
        "requirements/dev.txt",
        "requirements/nested/dev.txt",
        "requirements.in",
        "requirements/dev.in",
        "constraints.txt",
        "constraints-py312.txt",
        "uv.lock",
        "poetry.lock",
        "pdm.lock",
        "Pipfile",
        "Pipfile.lock",
        "pylock.toml",
        "pytest.toml",
        ".pytest.toml",
        "pytest.ini",
        ".pytest.ini",
        "tox.ini",
        "environment.yml",
        "environment.yaml",
        "conda-lock.yml",
        "pixi.toml",
        "pixi.lock",
        ".python-version",
        ".tool-versions",
        "mise.toml",
        "packages/a/pyproject.toml",
        "packages/a/requirements.txt",
        "packages/a/requirements/test.txt",
        "packages/a/requirements/test.in",
        "services/api/.python-version",
    ];

    const OTHER_FILES: [&str; 8] = [
        "requirements.md",
        "mypyproject.toml",
        "docs/requirements-guide.rst",
        "docs/notes.txt",
        "requirements/README.md",
        "notes/dev.in",
        "pyproject.toml.bak",
        "src/setup.py.orig",
    ];

    #[test]
    fn each_name_and_pattern_of_the_list_is_a_python_manifest() {
        for path in MANIFESTS {
            assert!(is_python_manifest(path), "{path}");
        }
    }

    #[test]
    fn entry_point_manifests_are_pyproject_setup_cfg_and_setup_py() {
        for path in ["pyproject.toml", "a/setup.cfg", "a/b/setup.py"] {
            assert!(is_entry_point_manifest(path), "{path}");
        }
        for path in ["requirements.txt", "a/pytest.ini", "a/setup.py.orig"] {
            assert!(!is_entry_point_manifest(path), "{path}");
        }
    }

    #[test]
    fn texts_that_can_declare_entry_points() {
        let declaring = [
            (
                "pyproject.toml",
                "[project.entry-points.pytest11]\nx = \"x\"\n",
            ),
            (
                "pyproject.toml",
                "[tool.poetry.plugins.\"pytest11\"]\nx = \"x\"\n",
            ),
            (
                "pyproject.toml",
                "[tool.flit.entrypoints.\"\\u0070ytest11\"]\nx = \"x\"\n",
            ),
            ("pyproject.toml", "[project\n"),
            (
                "setup.cfg",
                "[options.entry_points]\npytest11 =\n    x = x\n",
            ),
            (
                "setup.py",
                "setup(entry_points={\"pytest11\": [\"x = x\"]})\n",
            ),
        ];
        for (path, text) in declaring {
            assert!(can_declare_entry_points(path, text), "{path}: {text}");
        }
    }

    #[test]
    fn texts_without_a_pytest11_group_declare_no_entry_points() {
        let other = [
            ("pyproject.toml", "[project]\nname = \"x\"\n"),
            ("setup.cfg", "[metadata]\nname = x\n"),
            ("setup.py", "setup(name=\"x\")\n"),
        ];
        for (path, text) in other {
            assert!(!can_declare_entry_points(path, text), "{path}: {text}");
        }
    }

    #[test]
    fn other_files_are_not_python_manifests() {
        for path in OTHER_FILES {
            assert!(!is_python_manifest(path), "{path}");
        }
    }
}
