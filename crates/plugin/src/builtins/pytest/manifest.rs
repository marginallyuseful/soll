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
    fn other_files_are_not_python_manifests() {
        for path in OTHER_FILES {
            assert!(!is_python_manifest(path), "{path}");
        }
    }
}
