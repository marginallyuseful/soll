//! Tests for AliasMap alias resolution.
//!
//! Covers exact match, prefix match with subpath, regex with backreference,
//! no match, first-wins ordering, empty map, and serde roundtrip.

use soll_resolver::alias::{AliasEntry, AliasMap};

#[test]
fn test_alias_resolution_exact_match() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "vue".to_string(),
            replacement: "vue/dist/vue.esm-bundler.js".to_string(),
        }],
    };
    assert_eq!(
        map.resolve("vue"),
        Some("vue/dist/vue.esm-bundler.js".to_string())
    );
}

#[test]
fn test_alias_resolution_prefix_match_with_subpath() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "@".to_string(),
            replacement: "/src".to_string(),
        }],
    };
    assert_eq!(
        map.resolve("@/components/Button"),
        Some("/src/components/Button".to_string())
    );
}

#[test]
fn test_alias_resolution_prefix_match_no_slash_no_match() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "@app".to_string(),
            replacement: "/src".to_string(),
        }],
    };
    // "@application" does not start with "@app/", so no prefix match
    assert_eq!(map.resolve("@application"), None);
}

#[test]
fn test_alias_resolution_regex_with_backreference() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "^@/(.*)".to_string(),
            replacement: "/src/$1".to_string(),
        }],
    };
    assert_eq!(
        map.resolve("@/utils/helpers"),
        Some("/src/utils/helpers".to_string())
    );
}

#[test]
fn test_alias_resolution_no_match() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "@app".to_string(),
            replacement: "/src".to_string(),
        }],
    };
    assert_eq!(map.resolve("lodash"), None);
}

#[test]
fn test_alias_resolution_first_wins() {
    let map = AliasMap {
        entries: vec![
            AliasEntry {
                find: "@".to_string(),
                replacement: "/first".to_string(),
            },
            AliasEntry {
                find: "@".to_string(),
                replacement: "/second".to_string(),
            },
        ],
    };
    assert_eq!(map.resolve("@/foo"), Some("/first/foo".to_string()));
}

#[test]
fn test_alias_resolution_empty_map() {
    let map = AliasMap::new();
    assert!(map.is_empty());
    assert_eq!(map.resolve("anything"), None);
}

#[test]
fn test_alias_resolution_serde_roundtrip() {
    let map = AliasMap {
        entries: vec![
            AliasEntry {
                find: "@".to_string(),
                replacement: "/src".to_string(),
            },
            AliasEntry {
                find: "^utils/(.*)".to_string(),
                replacement: "/lib/$1".to_string(),
            },
        ],
    };
    let json = soll_core::json::to_string(&map).expect("serialize");
    let deserialized: AliasMap = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(map, deserialized);
}

#[test]
fn test_alias_resolution_regex_no_match() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "^@components/(.*)".to_string(),
            replacement: "/src/components/$1".to_string(),
        }],
    };
    assert_eq!(map.resolve("@utils/helpers"), None);
}

#[test]
fn test_alias_resolution_exact_match_takes_priority_over_regex() {
    // When an exact/prefix match exists before a regex entry, the exact match wins.
    let map = AliasMap {
        entries: vec![
            AliasEntry {
                find: "vue".to_string(),
                replacement: "vue/dist/vue.esm.js".to_string(),
            },
            AliasEntry {
                find: "^vue$".to_string(),
                replacement: "vue/dist/vue.runtime.js".to_string(),
            },
        ],
    };
    assert_eq!(map.resolve("vue"), Some("vue/dist/vue.esm.js".to_string()));
}

#[test]
fn test_alias_resolution_default_is_empty() {
    let map = AliasMap::default();
    assert!(map.is_empty());
    assert_eq!(map.entries.len(), 0);
}

#[test]
fn test_alias_resolution_regex_multiple_capture_groups() {
    let map = AliasMap {
        entries: vec![AliasEntry {
            find: "^@(\\w+)/(\\w+)$".to_string(),
            replacement: "/packages/$1/src/$2".to_string(),
        }],
    };
    assert_eq!(
        map.resolve("@core/utils"),
        Some("/packages/core/src/utils".to_string())
    );
}
