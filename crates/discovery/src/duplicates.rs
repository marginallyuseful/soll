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

    #[test]
    fn empty_input_returns_empty_vec() {
        assert_eq!(find_duplicate_files(&[]), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn all_unique_stems_returns_empty_vec() {
        let files = s(&["src/a.ts", "src/b.ts", "src/c.ts"]);
        assert_eq!(find_duplicate_files(&files), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn case_insensitive_collision() {
        let files = s(&["src/Button.tsx", "lib/button.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "button".to_string(),
                paths: vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()],
            }]
        );
    }

    #[test]
    fn extension_insensitive_collision() {
        let files = s(&["src/format.ts", "src/format.tsx"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "format".to_string(),
                paths: vec!["src/format.ts".to_string(), "src/format.tsx".to_string()],
            }]
        );
    }

    #[test]
    fn three_way_collision_returns_three_paths() {
        let files = s(&["a/x.ts", "b/x.ts", "c/X.tsx"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "x".to_string(),
                paths: vec![
                    "a/x.ts".to_string(),
                    "b/x.ts".to_string(),
                    "c/X.tsx".to_string(),
                ],
            }]
        );
    }

    #[test]
    fn multiple_independent_groups_sorted_by_stem() {
        let files = s(&[
            "src/utils/format.ts",
            "src/helpers/format.ts",
            "src/Button.tsx",
            "lib/button.ts",
        ]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![
                DuplicateGroup {
                    stem: "button".to_string(),
                    paths: vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()],
                },
                DuplicateGroup {
                    stem: "format".to_string(),
                    paths: vec![
                        "src/helpers/format.ts".to_string(),
                        "src/utils/format.ts".to_string(),
                    ],
                },
            ]
        );
    }

    #[test]
    fn non_colliding_multi_extension_pair() {
        // `Button.tsx` → stem `Button`; `Button.test.tsx` → stem `Button.test`.
        // Different stems, so no collision.
        let files = s(&["src/Button.tsx", "src/Button.test.tsx"]);
        assert_eq!(find_duplicate_files(&files), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn multi_extension_collision_on_dotted_stem() {
        let files = s(&["a/types.d.ts", "b/types.d.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "types.d".to_string(),
                paths: vec!["a/types.d.ts".to_string(), "b/types.d.ts".to_string()],
            }]
        );
    }

    #[test]
    fn dotfile_and_dotfile_with_extension_collide() {
        // `.eslintrc` and `.eslintrc.js` both have file_stem `.eslintrc`.
        let files = s(&["a/.eslintrc", "b/.eslintrc.js"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: ".eslintrc".to_string(),
                paths: vec!["a/.eslintrc".to_string(), "b/.eslintrc.js".to_string()],
            }]
        );
    }
}
