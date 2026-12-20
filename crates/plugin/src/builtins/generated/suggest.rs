use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use soll_core::path::RootRelativePath;
use soll_facts::custom::traits::FileFilter;

use super::comment_syntax::CommentSyntax;
use super::header::parse_header;

const HEADER_DIRECTORIES: [&str; 4] = ["dist", "build", "generated", "out"];
const HEADER_SCAN_BYTES: u64 = 4096;

/// Returns true when a file of `files` matches `glob`.
pub fn glob_matches_any_file(glob: &str, files: &[String]) -> bool {
    let filter = FileFilter::Glob(vec![glob.to_string()]);
    files
        .iter()
        .any(|file| filter.matches(&RootRelativePath::new(file)))
}

/// Proposes the `files` globs of `[plugins.generated]` for the tracked files of a build.
///
/// A file counts when it has a `@soll-generated` header, sits in a `dist`, `build`, `generated`
/// or `out` directory and has a comment syntax that the plugin knows. Files of the same depth
/// and extension become one glob, unless the glob also matches a file without a header. The
/// result is sorted and has no duplicates.
pub fn suggest_globs(files: &[String], root: &Path) -> Vec<String> {
    let header_files: Vec<&String> = files
        .iter()
        .filter(|file| {
            let mut components = file.split('/');
            let name = components.next_back().unwrap_or("");
            components.any(|component| HEADER_DIRECTORIES.contains(&component))
                && CommentSyntax::for_path(Path::new(name)).is_some()
        })
        .filter(|file| has_header(&root.join(file)))
        .collect();

    let mut groups: BTreeMap<(usize, String), Vec<&str>> = BTreeMap::new();
    for file in header_files {
        let extension = file.rsplit_once('.').map_or("", |(_, extension)| extension);
        groups
            .entry((file.split('/').count(), extension.to_string()))
            .or_default()
            .push(file);
    }

    let header_set: BTreeSet<&str> = groups.values().flatten().copied().collect();
    let mut globs = Vec::new();
    for ((_, extension), members) in groups {
        let glob = common_glob(&members, &extension);
        let filter = FileFilter::Glob(vec![glob.clone()]);
        let overmatches = files.iter().any(|file| {
            filter.matches(&RootRelativePath::new(file)) && !header_set.contains(file.as_str())
        });
        if overmatches {
            globs.extend(members.iter().map(|member| member.to_string()));
        } else {
            globs.push(glob);
        }
    }
    globs.sort_unstable();
    globs.dedup();
    globs
}

fn common_glob(members: &[&str], extension: &str) -> String {
    let split: Vec<Vec<&str>> = members
        .iter()
        .map(|member| member.split('/').collect())
        .collect();
    let depth = split[0].len();
    let mut segments: Vec<String> = (0..depth - 1)
        .map(|position| {
            let first = split[0][position];
            if split.iter().all(|parts| parts[position] == first) {
                first.to_string()
            } else {
                "*".to_string()
            }
        })
        .collect();
    segments.push(format!("*.{extension}"));
    segments.join("/")
}

fn has_header(path: &Path) -> bool {
    let Some(syntax) = CommentSyntax::for_path(path) else {
        return false;
    };
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::new();
    if file.take(HEADER_SCAN_BYTES).read_to_end(&mut head).is_err() {
        return false;
    }
    parse_header(&String::from_utf8_lossy(&head), &syntax).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_glob_matches_a_file_that_fits_the_pattern() {
        let tracked = files(&["a/dist/index.js", "src/main.ts"]);

        assert!(glob_matches_any_file("a/dist/*.js", &tracked));
        assert!(!glob_matches_any_file("b/dist/*.js", &tracked));
        assert!(!glob_matches_any_file("a/dist/*.js", &[]));
    }
}
