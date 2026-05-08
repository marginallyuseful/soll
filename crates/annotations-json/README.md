# soll-annotations-json

Decodes typed `Annotations` bags into `serde_json::Value` maps via
the `TypeTag` dispatcher. Used by `soll inspect` and the napi
`getGraph` method to expose annotations as idiomatic JSON.

The crate is pure — no filtering, no I/O. Callers add filters on top.
