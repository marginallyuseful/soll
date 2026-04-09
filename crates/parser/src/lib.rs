//! Source file parser for the filescope import-graph analyzer.
//!
//! Uses a lightweight custom lexer to extract static imports and exports from
//! TypeScript/TSX source files, and tree-sitter for Kotlin files. The parsed
//! output feeds into the graph crate for DAG construction.

pub mod kotlin;
pub mod token;
pub mod traits;
pub mod ts_parser;
pub mod types;

pub use kotlin::KotlinParser;
pub use traits::{LanguageParser, TypeScriptParser};
pub use ts_parser::parse_typescript;
pub use types::*;
