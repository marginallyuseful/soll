//! Reads the pytest configuration of a repository for soll.
//!
//! Pytest loads conftest.py files, plugins and config files that no import names.
//! This crate answers which files are tests and which of these extra files apply to them.

mod addopts;
mod config;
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
pub use projects::{PluginModule, PytestProjects};
pub use settings::Settings;
