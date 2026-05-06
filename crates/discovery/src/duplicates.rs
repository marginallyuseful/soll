//! Detects filename collisions across the discovered source-file set.
//!
//! Two files collide when their lowercase basename stems
//! (`Path::file_stem()`, lowercased) are equal. The check is strict:
//! every collision is reported, with no allowlist or path-based filtering.
//! Caller filters the result if needed.
//!
//! Pure and total — no I/O, no panics, O(N) over the input slice.

use std::collections::HashMap;
use std::path::Path;

/// A group of files sharing the same lowercase basename stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateGroup {
    /// The lowercase stem (filename minus final extension) all paths share.
    pub stem: String,
    /// Root-relative paths sharing this stem. Sorted ascending. ≥2 entries.
    pub paths: Vec<String>,
}

/// Group input paths by `lowercase(file_stem())` and return groups with ≥2 entries.
///
/// Sort: groups by stem ascending; paths within a group ascending.
/// Empty input or all-unique stems → empty Vec.
/// Paths whose `file_stem()` is `None` are silently skipped.
pub fn find_duplicate_files(files: &[String]) -> Vec<DuplicateGroup> {
    let mut buckets: HashMap<String, Vec<String>> = HashMap::new();

    for path in files {
        let Some(stem) = Path::new(path).file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let key = stem.to_lowercase();
        buckets.entry(key).or_default().push(path.clone());
    }

    let mut groups: Vec<DuplicateGroup> = buckets
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .map(|(stem, mut paths)| {
            paths.sort();
            DuplicateGroup { stem, paths }
        })
        .collect();

    groups.sort_by(|a, b| a.stem.cmp(&b.stem));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn two_files_same_stem_group_together() {
        let files = s(&["lib/button.ts", "src/button.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "button".to_string(),
                paths: vec!["lib/button.ts".to_string(), "src/button.ts".to_string()],
            }]
        );
    }
}
