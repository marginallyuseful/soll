//! `soll-facts` — file-level fact extraction and caching for Soll.
//!
//! # Why this crate exists
//!
//! The graph and resolver crates need stable, hashable snapshots of per-file
//! information (imports, exports, content hash) so that the daemon and CLI can
//! decide which files have changed and rebuild only the affected edges.  This
//! crate owns that extraction pipeline: parse a source file, pull out the facts
//! that matter for graph construction, and produce a deterministic hash that can
//! be stored in the KV store and compared on the next run.
//!
//! # How to use
//!
//! The four sub-modules form a pipeline:
//!
//! 1. `types`      — shared data types (`FileFact`, `FactHash`, …)
//! 2. `extract`    — parse a source file and produce a `FileFact`
//! 3. `collection` — batch-extract facts for a set of paths
//! 4. `custom`     — extension points for user-defined fact kinds

/// Shared data types for facts: `FileFact`, `FactHash`, and related structs.
///
/// All other modules in this crate depend on the types defined here.  Keeping
/// them in one place makes it easy to understand the full data model without
/// reading implementation code.
pub mod types;

/// Single-file fact extraction.
///
/// Given a file path and its source text, `extract` runs the oxc parser
/// and produces a `FileFact` containing the imports, exports, and content hash
/// for that file.  This is the hot path — every changed file goes through here
/// on every incremental build.
pub mod extract;

/// Batch fact collection over a set of file paths.
///
/// `collection` wraps `extract` with parallel execution and deduplication.
/// Callers that need to refresh facts for many files at once (e.g., the initial
/// full-graph build) should use this module rather than calling `extract`
/// directly.
pub mod collection;

/// Fact collector plugin system.
///
/// `custom` provides the [`FactCollector`](custom::traits::FactCollector) trait
/// and built-in implementations (TestCase, JestMock, DynamicRequire, ReactLazy)
/// that walk the oxc AST after core parsing to extract additional facts.
/// Collectors are opt-in via [`FactCollectorRegistry`](custom::registry::FactCollectorRegistry).
/// Bidirectional conversion between interner-based facts and string-based cached facts.
///
/// Bridges the `FileFact` / `ParsedFile` world (interner-based) and the
/// `CachedFileFact` world (string-based) so facts can be serialised to and
/// deserialised from the persistent cache without losing information.
pub mod cache_convert;

/// Config-driven fact collector composition.
///
/// Builds a [`FactCollectorRegistry`](custom::registry::FactCollectorRegistry)
/// from a [`SollConfig`](soll_core::config::SollConfig).
pub mod compose;

pub mod custom;

mod css;
pub mod incomplete_parse;
/// Fact annotations for Python files: the parser annotations and the sites with an unknown reach.
pub mod python;

/// The files that a Sass or Less stylesheet loads.
pub mod stylesheet;
