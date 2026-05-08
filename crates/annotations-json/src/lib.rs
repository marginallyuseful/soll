//! Decodes typed `Annotations` bags into `serde_json::Value` maps.
//!
//! Re-exports the pure decoder; callers compose filters on top.

mod decode;

pub use decode::decode_annotations;
