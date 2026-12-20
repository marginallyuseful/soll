//! File-type classification for the soll static analysis pipeline.
//!
//! Every file that enters the graph needs a stable, exhaustive category so
//! downstream components (parser selection, dependency resolution, hashing)
//! can dispatch without inspecting paths themselves. This module owns that
//! single classification step.
//!
//! Use `FileCategory::from_path` to classify any path by its extension.

use std::path::Path;

/// The source-code language a file is written in.
///
/// Used to select the correct tree-sitter grammar and resolver strategy.
/// Carry this variant inside `FileCategory::Source` so callers that only
/// care about source files can match on the language directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// TypeScript — `.ts` files.
    TypeScript,
    /// TypeScript with JSX — `.tsx` files.
    TypeScriptReact,
    /// JavaScript — `.js` files.
    JavaScript,
    /// JavaScript with JSX — `.jsx` files.
    JavaScriptReact,
    /// Rust — `.rs` files.
    Rust,
    /// Kotlin — `.kt` and `.kts` files.
    Kotlin,
    /// PHP — `.php` files.
    Php,
    /// Python — `.py` files. Stub files (`.pyi`) are not Python source.
    Python,
    /// GitHub Actions — `.yml` and `.yaml` files under `.github/workflows/`
    /// and `.github/actions/*/action.yml`.
    GitHubActions,
}

impl Language {
    /// Returns `true` when the tree-sitter **TypeScript** grammar family should
    /// be used to parse this language.
    ///
    /// Both TypeScript and JavaScript variants share the same grammar family
    /// (tree-sitter-typescript), so this helper lets parsers avoid a verbose
    /// match arm for every variant.
    pub fn is_typescript_family(&self) -> bool {
        matches!(
            self,
            Language::TypeScript
                | Language::TypeScriptReact
                | Language::JavaScript
                | Language::JavaScriptReact
        )
    }

    /// Returns `true` when this language is Kotlin.
    ///
    /// Use this predicate to gate Kotlin-specific logic (e.g. selecting the
    /// Kotlin tree-sitter grammar or Gradle/Maven resolver strategy) without
    /// writing a verbose match arm on every call site.
    pub fn is_kotlin(&self) -> bool {
        matches!(self, Language::Kotlin)
    }

    /// Returns `true` when this language is Rust.
    ///
    /// Use this predicate to gate Rust-specific logic (e.g. selecting the
    /// Rust tree-sitter grammar or `use`-path resolver strategy) without
    /// writing a verbose match arm on every call site.
    pub fn is_rust(&self) -> bool {
        matches!(self, Language::Rust)
    }

    /// Returns `true` when this language is PHP.
    ///
    /// Use this predicate to gate PHP-specific parser and resolver logic
    /// without matching on the full `Language` enum in every call site.
    pub fn is_php(&self) -> bool {
        matches!(self, Language::Php)
    }

    /// Returns `true` when this language is Python.
    ///
    /// Use this predicate to gate Python-specific parser and resolver logic
    /// without matching on the full `Language` enum in every call site.
    pub fn is_python(&self) -> bool {
        matches!(self, Language::Python)
    }

    /// Returns `true` when this language is GitHub Actions.
    ///
    /// Use this predicate to gate GHA-specific parser and resolver logic
    /// without matching on the full `Language` enum in every call site.
    pub fn is_gha(&self) -> bool {
        matches!(self, Language::GitHubActions)
    }
}

/// A structured data format used for configuration or manifest files.
///
/// Separated from `Language` because data files are not parsed for import
/// graphs — they are tracked for content-hash invalidation only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataLanguage {
    /// JSON — `.json` files.
    Json,
    /// YAML — `.yaml` and `.yml` files.
    Yaml,
    /// TOML — `.toml` files.
    Toml,
}

/// The broad category of a file as seen by the soll pipeline.
///
/// This is the top-level dispatch type: most components switch on
/// `FileCategory` first and then inspect the inner variant only when
/// needed. Keeping the unknown case explicit prevents silent failures
/// when encountering file types the pipeline does not support yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileCategory {
    /// A parseable source file in the given language.
    Source(Language),
    /// A structured data file (manifests, configs) tracked for invalidation.
    Data(DataLanguage),
    /// A non-source, non-data project file (CSS, HTML, Markdown, etc.) that
    /// projects reference but that the import-graph pipeline does not parse.
    Config,
    /// Any extension (or absence of extension) not recognised by the pipeline.
    Unknown,
}

impl FileCategory {
    /// Classify a file by its extension.
    ///
    /// Matching is **case-sensitive** and based solely on the last path
    /// component's extension. No filesystem access is performed, so the path
    /// does not need to exist.
    ///
    /// # Examples
    ///
    /// ```
    /// use soll_core::category::{FileCategory, Language};
    /// use std::path::Path;
    ///
    /// assert_eq!(
    ///     FileCategory::from_path(Path::new("src/main.ts")),
    ///     FileCategory::Source(Language::TypeScript),
    /// );
    /// ```
    pub fn from_path(path: &Path) -> Self {
        // Check GHA patterns before extension dispatch so that workflow and
        // composite-action YAML files are promoted to Source rather than Data.
        if is_gha_path(path) {
            return FileCategory::Source(Language::GitHubActions);
        }

        let ext = match path.extension().and_then(|e| e.to_str()) {
            Some(e) => e,
            None => return FileCategory::Unknown,
        };

        match ext {
            "ts" | "mts" | "cts" => FileCategory::Source(Language::TypeScript),
            "tsx" => FileCategory::Source(Language::TypeScriptReact),
            "js" | "mjs" | "cjs" => FileCategory::Source(Language::JavaScript),
            "jsx" => FileCategory::Source(Language::JavaScriptReact),
            "rs" => FileCategory::Source(Language::Rust),
            "kt" | "kts" => FileCategory::Source(Language::Kotlin),
            "php" => FileCategory::Source(Language::Php),
            "py" => FileCategory::Source(Language::Python),
            "json" => FileCategory::Data(DataLanguage::Json),
            "yaml" | "yml" => FileCategory::Data(DataLanguage::Yaml),
            "toml" => FileCategory::Data(DataLanguage::Toml),
            "css" | "html" | "md" => FileCategory::Config,
            _ => FileCategory::Unknown,
        }
    }

    /// Classifies a file using a root-relative path for GHA detection.
    ///
    /// Same as [`from_path`](Self::from_path) but uses the root-relative
    /// path string for GitHub Actions pattern matching, avoiding false
    /// positives from absolute path prefixes. Call this when the
    /// root-relative path is available (e.g., in `extract_file_fact`).
    pub fn from_root_relative(rel_path: &str, path: &Path) -> Self {
        if is_gha_rel_path(rel_path) {
            return FileCategory::Source(Language::GitHubActions);
        }
        Self::from_path(path)
    }
}

/// Returns `true` if the path matches a GitHub Actions file pattern.
///
/// Delegates to [`is_gha_rel_path`] after converting the path to a string.
/// Only matches root-relative paths (starting with `.github/`), not
/// absolute paths. Use [`FileCategory::from_root_relative`] for absolute
/// path contexts where the root-relative string is available.
fn is_gha_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let normalized: std::borrow::Cow<'_, str> = if s.contains('\\') {
        s.replace('\\', "/").into()
    } else {
        s
    };
    is_gha_rel_path(&normalized)
}

/// Returns `true` if a root-relative path string matches a GHA file pattern.
///
/// Recognises two canonical locations:
/// - `.github/workflows/<file>.yml` or `.yaml` (direct children only)
/// - `.github/actions/<name>/action.yml` or `action.yaml`
///
/// The path must be root-relative (starting with `.github/`). Absolute
/// paths will not match.
fn is_gha_rel_path(rel: &str) -> bool {
    let Some(suffix) = rel.strip_prefix(".github/") else {
        return false;
    };

    // .github/workflows/<file>.yml or .yaml
    if let Some(rest) = suffix.strip_prefix("workflows/") {
        if !rest.contains('/')
            && (rest.ends_with(".yml") || rest.ends_with(".yaml"))
            && rest.len() > 4
        {
            return true;
        }
    }

    // .github/actions/<name>/action.yml or action.yaml
    if let Some(rest) = suffix.strip_prefix("actions/") {
        if let Some(slash_pos) = rest.find('/') {
            let after_name = &rest[slash_pos + 1..];
            if (after_name == "action.yml" || after_name == "action.yaml") && slash_pos > 0 {
                return true;
            }
        }
    }

    false
}
