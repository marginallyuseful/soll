//! Core types and utilities shared across all soll crates.
//!
//! Provides the foundational building blocks: error diagnostics, interned identifiers,
//! string interning, workspace topology, and portable path addressing. Every other crate
//! in the workspace depends on `soll_core`.

pub mod annotations;
pub mod category;
pub mod concurrent_interner;
pub mod config;
pub mod error;
pub mod gha;
pub mod ids;
pub mod interner;
pub mod json;
pub mod jsonc;
pub mod path;
pub mod plugin_config;
pub mod selector;
pub mod symbol_flow;
pub mod vfs;
pub mod workspace;

pub use annotations::{Annotation, AnnotationKey, Annotations, TypeTag};
pub use category::{DataLanguage, FileCategory, Language};
pub use concurrent_interner::ConcurrentInterner;
pub use config::SollConfig;
pub use error::{Diagnostic, DiagnosticBag, ErrorCode, LineColumn, Span};
pub use gha::{
    GhaJobInfo, GHA_AFFECTED_JOBS, GHA_ALL_JOBS, GHA_JOB, GHA_JOB_HASHES, GHA_JOB_USES,
    GHA_NEEDS_GRAPH, GHA_RUN_NAMED, GHA_RUN_NODE, GHA_RUN_TOKENS, GHA_RUN_UNKNOWN_DIRECTORY,
};
pub use ids::{FileId, ModuleSpecifier, SymbolId};
pub use interner::{InternId, Interner, InternerExt};
pub use path::{normalize_path, RootRelativePath};
pub use selector::FactSelector;
pub use symbol_flow::{SymbolFlow, SYMBOL_FLOW};
pub use vfs::{MemoryFs, OsFs, Vfs};
pub use workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology};
