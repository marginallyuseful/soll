//! Core types and utilities shared across all filescope crates.
//!
//! Provides the foundational building blocks: error diagnostics, interned identifiers,
//! string interning, and workspace topology. Every other crate in the workspace depends
//! on `filescope_core`.

pub mod error;
pub mod ids;
pub mod interner;
pub mod vfs;
pub mod workspace;

pub use error::{Diagnostic, DiagnosticBag, ErrorCode, Span};
pub use ids::{FileId, ModuleSpecifier, SymbolId};
pub use interner::{InternId, Interner, InternerExt};
pub use vfs::{MemoryFs, OsFs, Vfs};
pub use workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology};
