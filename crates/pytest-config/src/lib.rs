//! Reads the pytest configuration of a repository for soll.
//!
//! Pytest loads conftest.py files, plugins and config files that no import names.
//! This crate answers which files are tests and which of these extra files apply to them.

mod addopts;
mod config;
mod entry_points;
mod fnmatch;
mod glob;
mod ini;
mod options;
mod paths;
mod projects;
mod settings;
mod words;

pub use addopts::{AddOpts, ImportMode};
pub use config::{ConfigFile, ConfigKind, Diagnostic};
pub use entry_points::{classify_entry_points, is_entry_point_manifest, EntryPointDeclarations};
pub use projects::{PluginModule, PytestProjects, ScopeCache, SysPathPart, UnreadEntryPoints};
pub use settings::Settings;
