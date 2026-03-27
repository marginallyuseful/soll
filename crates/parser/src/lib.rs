//! Source file parser for the filescope import-graph analyzer.
//!
//! Uses tree-sitter to extract imports, exports, dynamic imports, and test cases
//! from TypeScript/TSX source files. The parsed output feeds into the graph crate
//! for DAG construction.

pub mod types;
pub mod typescript;

pub use types::*;
pub use typescript::parse_typescript;
