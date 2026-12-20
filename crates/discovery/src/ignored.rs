use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;

use crate::git::resolve_git_dir;

const GITIGNORE_FILE: &str = ".gitignore";

/// Answers which directory of a root-relative path git ignores.
///
/// The rules come from the sources that the discovery walker reads: each `.gitignore` among
/// the discovered files, `.git/info/exclude` and the global ignore file. A deeper
/// `.gitignore` takes precedence over a shallower one. The path does not need to exist, so
/// the answer holds for an output directory that an install step has not written yet.
pub struct IgnoreRules {
    root: PathBuf,
    directory_rules: Vec<(String, Gitignore)>,
    exclude: Gitignore,
    global: Gitignore,
}

impl IgnoreRules {
    /// Loads the rules of the repository at `root`.
    ///
    /// `files` are the root-relative paths of the discovered files. An unreadable rule file
    /// adds no rules.
    pub fn load(root: &Path, files: &[String]) -> Self {
        let mut directory_rules: Vec<(String, Gitignore)> = files
            .iter()
            .filter_map(|file| {
                let directory = if file == GITIGNORE_FILE {
                    ""
                } else {
                    file.strip_suffix(&format!("/{GITIGNORE_FILE}"))?
                };
                let mut builder = GitignoreBuilder::new(root.join(directory));
                builder.add(root.join(file));
                Some((directory.to_string(), builder.build().ok()?))
            })
            .collect();
        directory_rules.sort_by_key(|rules| std::cmp::Reverse(rules.0.len()));
        let mut exclude_builder = GitignoreBuilder::new(root);
        if let Some(git_dir) = resolve_git_dir(root) {
            exclude_builder.add(git_dir.join("info").join("exclude"));
        }
        Self {
            root: root.to_path_buf(),
            directory_rules,
            exclude: exclude_builder
                .build()
                .unwrap_or_else(|_| Gitignore::empty()),
            global: Gitignore::global().0,
        }
    }

    /// Returns the shallowest ignored prefix of `path`, or `None` when git ignores no prefix.
    ///
    /// The prefix is a directory, or the whole path when only the last component is ignored.
    pub fn ignored_prefix(&self, path: &str) -> Option<String> {
        let components: Vec<&str> = path.split('/').collect();
        (1..=components.len()).find_map(|length| {
            let prefix = components[..length].join("/");
            let is_directory = length < components.len();
            self.is_ignored(&prefix, is_directory).then_some(prefix)
        })
    }

    fn is_ignored(&self, path: &str, is_directory: bool) -> bool {
        let absolute = self.root.join(path);
        let applicable = self.directory_rules.iter().filter(|(directory, _)| {
            directory.is_empty() || path.starts_with(&format!("{directory}/"))
        });
        let decision = applicable
            .map(|(_, rules)| rules.matched(&absolute, is_directory))
            .chain([
                self.exclude.matched(&absolute, is_directory),
                self.global.matched(&absolute, is_directory),
            ])
            .find(|decision| !matches!(decision, Match::None));
        matches!(decision, Some(Match::Ignore(_)))
    }
}
