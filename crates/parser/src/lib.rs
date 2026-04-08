//! Source file parser for the filescope import-graph analyzer.
//!
//! Uses oxc_parser to extract imports, exports, dynamic imports, and test cases
//! from TypeScript/TSX source files. The parsed output feeds into the graph crate
//! for DAG construction.

pub mod traits;
pub mod types;
pub mod typescript;

pub use traits::{LanguageParser, TypeScriptParser};
pub use types::*;
pub use typescript::parse_typescript;
