//! Source file parser for the filescope import-graph analyzer.
//!
//! Uses a lightweight custom lexer to extract static imports and exports from
//! TypeScript/TSX source files. The parsed output feeds into the graph crate
//! for DAG construction. Dynamic `import()` calls are not extracted.

pub mod token;
pub mod ts_parser;
pub mod types;

pub use ts_parser::parse_typescript;
pub use types::*;
