//! Annotation extraction from graph nodes with display filtering.
//!
//! Converts the binary [`Annotations`] bag on a [`FileNode`](soll_graph::FileNode)
//! into a `HashMap<String, serde_json::Value>` for JSON output, applying
//! display filters to control which keys appear. Follows the same
//! pattern as `annotations_for_file` in `soll-cli`.

use std::collections::HashMap;

use soll_core::annotations::Annotations;

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// Iterates all raw entries, attempts `serde_json::from_slice` on each,
/// and includes entries that successfully deserialize. Applies the display
/// filter to control which keys appear in the result.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&entry.value) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Tests whether an annotation key should be included given the display filter.
fn should_include_key(key: &str, filter: &DisplayFilter) -> bool {
    match filter {
        DisplayFilter::All => true,
        DisplayFilter::Hide(keys) => !keys.iter().any(|k| k == key),
        DisplayFilter::Show(keys) => keys.iter().any(|k| k == key),
    }
}
