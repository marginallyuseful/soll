//! Gradle workspace discovery.
//!
//! Parses `settings.gradle.kts` or `settings.gradle` files to discover Gradle
//! workspace modules and builds a [`WorkspaceTopology`]. Implements the
//! [`WorkspaceDiscovery`] trait from `filescope-core`.
//!
//! # Why static settings parsing
//!
//! Gradle project structure is declared in `settings.gradle(.kts)` via
//! `include()` directives. For convention-following projects (the vast
//! majority), static parsing of these files provides accurate module
//! discovery without requiring a JVM or Gradle installation. The Kotlin DSL
//! (`settings.gradle.kts`) and Groovy DSL (`settings.gradle`) are both
//! supported.
//!
//! # Limitations
//!
//! Dynamic configuration (e.g., programmatic `include()` calls in loops,
//! `apply from:` includes) is not evaluated. Projects that rely heavily on
//! dynamic settings will need the Gradle Tooling API approach (future work).

use std::path::{Path, PathBuf};

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};

/// Gradle workspace discovery implementation.
///
/// Reads `settings.gradle.kts` (preferred) or `settings.gradle` from the
/// workspace root, extracts the `rootProject.name` and `include()` directives,
/// and builds a [`WorkspaceTopology`].
///
/// When `settings.gradle.kts` and `settings.gradle` both exist, the Kotlin
/// DSL variant is preferred (matching Gradle's own behavior).
///
/// Returns an empty topology (not an error) when no settings file exists,
/// enabling language auto-detection to safely probe for Gradle projects.
#[derive(Debug)]
pub struct GradleWorkspaceDiscovery;

impl WorkspaceDiscovery for GradleWorkspaceDiscovery {
    /// Discovers all Gradle modules under `root` and returns the workspace topology.
    ///
    /// Reads the settings file to determine included modules. Each module's
    /// Gradle path (e.g. `:libs:core`) is mapped to a filesystem path
    /// (`libs/core`) relative to the project root.
    ///
    /// When no `include()` directives are found but a settings file exists,
    /// the project is treated as single-module with path `"."`.
    ///
    /// All file access goes through `vfs` — no `std::fs` calls are made.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let kts_path = root.join("settings.gradle.kts");
        let groovy_path = root.join("settings.gradle");

        // Prefer .kts over Groovy (matches Gradle's own preference).
        let settings_content = if vfs.is_file(&kts_path) {
            match vfs.read_to_string(&kts_path) {
                Ok(c) => c,
                Err(_) => return Ok(WorkspaceTopology::empty()),
            }
        } else if vfs.is_file(&groovy_path) {
            match vfs.read_to_string(&groovy_path) {
                Ok(c) => c,
                Err(_) => return Ok(WorkspaceTopology::empty()),
            }
        } else {
            return Ok(WorkspaceTopology::empty());
        };

        let parsed = parse_settings(&settings_content);

        // Single-module project: settings file exists but no includes.
        if parsed.includes.is_empty() {
            let name = parsed.root_project_name.unwrap_or_default();
            let pkg = WorkspacePackage {
                name,
                path: PathBuf::from("."),
                main_entry: None,
                source_entry: None,
            };
            return Ok(WorkspaceTopology::new(root.to_path_buf(), vec![pkg]));
        }

        // Multi-module project: map each include to a WorkspacePackage.
        let packages = parsed
            .includes
            .iter()
            .map(|module_name| {
                let fs_path = gradle_path_to_fs_path(module_name);
                WorkspacePackage {
                    name: module_name.clone(),
                    path: fs_path,
                    main_entry: None,
                    source_entry: None,
                }
            })
            .collect();

        Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
    }
}

/// Parsed representation of a Gradle settings file.
///
/// Only the fields needed for workspace topology are extracted.
#[derive(Debug, Default)]
struct ParsedSettings {
    /// Value from `rootProject.name = "..."`.
    root_project_name: Option<String>,
    /// Module paths from `include(...)` directives (e.g. `":service-a"`).
    includes: Vec<String>,
}

/// Parses a settings.gradle(.kts) string and extracts workspace-relevant fields.
///
/// Handles both Kotlin DSL and Groovy DSL syntax:
/// - Kotlin DSL: `include(":module-a")`, `include(":module-a", ":module-b")`
/// - Groovy DSL: `include ':module-a'`, `include ':module-a', ':module-b'`
/// - Root project name: `rootProject.name = "name"` or `rootProject.name = 'name'`
fn parse_settings(content: &str) -> ParsedSettings {
    let mut result = ParsedSettings::default();

    for line in content.lines() {
        let trimmed = line.trim();

        // rootProject.name = "name" or rootProject.name = 'name'
        if let Some(name) = extract_root_project_name(trimmed) {
            result.root_project_name = Some(name);
            continue;
        }

        // include(...) or include '...' directives
        if let Some(after_include) = trimmed.strip_prefix("include") {
            let modules = extract_include_args(after_include);
            result.includes.extend(modules);
        }
    }

    result
}

/// Extracts the root project name from a `rootProject.name = "..."` line.
///
/// Supports both single and double quotes.
fn extract_root_project_name(line: &str) -> Option<String> {
    // Match: rootProject.name = "value" or rootProject.name = 'value'
    if !line.starts_with("rootProject.name") {
        return None;
    }

    let after_eq = line.find('=').map(|i| line[i + 1..].trim())?;
    extract_quoted_string(after_eq)
}

/// Extracts module names from the arguments portion of an `include` directive.
///
/// Handles:
/// - `(":module-a")` — Kotlin DSL single arg
/// - `(":module-a", ":module-b")` — Kotlin DSL multi arg
/// - ` ':module-a'` — Groovy DSL single arg
/// - ` ':module-a', ':module-b'` — Groovy DSL multi arg
fn extract_include_args(args_str: &str) -> Vec<String> {
    let trimmed = args_str.trim();

    // Strip surrounding parentheses if present (Kotlin DSL).
    let inner = if trimmed.starts_with('(') && trimmed.ends_with(')') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };

    // Split by commas and extract each quoted string.
    inner
        .split(',')
        .filter_map(|part| extract_quoted_string(part.trim()))
        .collect()
}

/// Extracts a string value from a quoted literal (single or double quotes).
///
/// Returns `None` if the input doesn't start with a quote character or
/// no matching closing quote is found.
fn extract_quoted_string(s: &str) -> Option<String> {
    let quote = s.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &s[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

/// Converts a Gradle module path to a filesystem path.
///
/// Gradle module paths use `:` as separator (e.g. `:libs:core`). The leading
/// colon is stripped (it denotes the root project) and remaining colons become
/// directory separators.
///
/// # Examples
///
/// - `:service-a` → `service-a`
/// - `:libs:core` → `libs/core`
/// - `service-a` (no leading colon) → `service-a`
fn gradle_path_to_fs_path(module_path: &str) -> PathBuf {
    let stripped = module_path.strip_prefix(':').unwrap_or(module_path);
    PathBuf::from(stripped.replace(':', "/"))
}
