//! Package.json `main` and `exports` field resolution.
//!
//! Resolves a bare specifier (e.g. `@scope/logger`) or subpath
//! (e.g. `@scope/logger/utils`) through the target package's
//! `exports` map or `main` field, following Node.js resolution
//! semantics.
