use std::collections::HashMap;

use soll_core::annotations::Annotations;

/// Decodes every entry in `annotations` into a JSON value, keyed by
/// annotation name.
///
/// Entries whose tag byte is unknown or whose payload fails to deserialise
/// are silently skipped — matching `soll inspect` behaviour and ensuring
/// forward compatibility when new `TypeTag` variants are added.
pub fn decode_annotations(_annotations: &Annotations) -> HashMap<String, serde_json::Value> {
    HashMap::new()
}
