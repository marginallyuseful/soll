//! `WranglerConfigCollector` — extracts Cloudflare Workers configuration from
//! `wrangler.toml` and `wrangler.jsonc` files.
//!
//! Recognises wrangler configuration files via [`data_file_filter`]. The
//! pipeline reads the file, converts TOML content to a `serde_json::Value`
//! (or strips JSONC comments and parses as JSON), and passes the result to
//! [`collect`] as `AstContext::Json`. Parsed configuration is stored as a
//! `"wrangler_config"` annotation in the output.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`data_file_filter`]: WranglerConfigCollector::data_file_filter
//! [`collect`]: WranglerConfigCollector::collect

use soll_core::{category::Language, Diagnostic, DiagnosticBag, ErrorCode, Interner};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Wrangler configuration relevant to soll's graph construction.
///
/// Captures the fields from `wrangler.toml` or `wrangler.jsonc` that the
/// import graph needs: the worker entry point (`main`), the worker name
/// for multi-worker disambiguation, and service binding targets that create
/// inter-worker dependency edges.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WranglerConfig {
    /// Worker entry point source file (the `main` field).
    ///
    /// When present, the specifier reducer resolves `cloudflare:workers`
    /// imports to this file. When absent, a `WranglerMainMissing` diagnostic
    /// is emitted during collection.
    pub main: Option<String>,

    /// Worker name for multi-worker disambiguation.
    ///
    /// Used to correlate `[[services]]` targets across multiple wrangler
    /// config files in a monorepo. `None` when the config omits `name`.
    pub name: Option<String>,

    /// Service binding targets from `[[services]]`.
    ///
    /// Each entry represents one `[[services]]` block with a `binding`
    /// variable name and a `service` target worker name. The graph reducer
    /// uses these to create cross-worker dependency edges.
    pub services: Vec<ServiceBinding>,
}

/// A single `[[services]]` entry from a wrangler configuration file.
///
/// Maps a binding variable name (used in worker code as
/// `env.BINDING_NAME`) to a target worker name. The graph reducer
/// resolves the `service` field against discovered wrangler configs
/// to create inter-worker dependency edges.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ServiceBinding {
    /// The binding variable name (e.g., "AUTH").
    pub binding: String,
    /// The target worker name.
    pub service: String,
}

/// Extracts Cloudflare Workers configuration from `wrangler.toml` and
/// `wrangler.jsonc` files.
///
/// Operates on JSON data files only — the pipeline converts TOML content
/// to a `serde_json::Value` (or strips JSONC comments and parses as JSON)
/// before calling [`collect`]. The collector inspects the top-level object
/// for `main`, `name`, and `services` fields.
///
/// The resulting config is stored in `CollectorOutput.annotations` under the
/// key `"wrangler_config"`.
///
/// [`collect`]: WranglerConfigCollector::collect
#[derive(Debug)]
pub struct WranglerConfigCollector {
    /// Glob filter for wrangler configuration files.
    ///
    /// Matches `**/wrangler.toml` and `**/wrangler.jsonc`. The pipeline uses
    /// this to trigger the TOML/JSONC read + parse path in `extract_data_file`.
    data_file_filter: FileFilter,
}

impl WranglerConfigCollector {
    /// Creates a new `WranglerConfigCollector` with its default glob patterns.
    pub fn new() -> Self {
        Self {
            data_file_filter: FileFilter::Glob(vec![
                "**/wrangler.toml".to_owned(),
                "**/wrangler.jsonc".to_owned(),
            ]),
        }
    }
}

impl Default for WranglerConfigCollector {
    /// Returns a new `WranglerConfigCollector` with default configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for WranglerConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "WranglerConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// Returns an empty slice because wrangler config is a data file, not a
    /// source file in any supported language. The collector is triggered
    /// solely through [`data_file_filter`](Self::data_file_filter).
    fn languages(&self) -> &[Language] {
        &[]
    }

    /// No AST is needed — the collector works from the pre-parsed JSON value.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    /// No source file filter — this collector only handles data files.
    fn file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Opts this collector into data file processing for wrangler config files.
    ///
    /// When a file matches this filter, the pipeline reads it, converts to a
    /// `serde_json::Value`, and calls [`collect`] with `AstContext::Json`.
    ///
    /// [`collect`]: WranglerConfigCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.data_file_filter)
    }

    /// Extract Cloudflare Workers configuration from the JSON value.
    ///
    /// Dispatches on the AST context variant:
    ///
    /// - `AstContext::Json { value }` — extracts `main`, `name`, and `services`
    ///   from the top-level object and populates a [`WranglerConfig`].
    /// - Any other variant — returns `CollectorOutput::default()` without error.
    ///
    /// Emits a [`WranglerMainMissing`](ErrorCode::WranglerMainMissing) diagnostic
    /// when the `main` field is absent. The annotation is always stored (even
    /// with `main: None`) so downstream consumers can distinguish "config exists
    /// but has no main" from "no config at all".
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let value = match &ctx.ast {
            AstContext::Json { value } => value,
            _ => return CollectorOutput::default(),
        };

        let config = extract_wrangler_config(value);

        // Emit diagnostic when `main` is absent — downstream reducers need
        // this field to resolve `cloudflare:workers` imports.
        if config.main.is_none() {
            diagnostics.push(
                Diagnostic::new(
                    ErrorCode::WranglerMainMissing,
                    format!("wrangler config {} has no `main` field", ctx.path.as_str()),
                )
                .with_file(ctx.path.as_str().to_owned()),
            );
        }

        let mut output = CollectorOutput::default();
        output.annotations.set("wrangler_config", &config);
        output
    }
}

/// Extracts a [`WranglerConfig`] from a JSON-converted wrangler config value.
///
/// Reads `main` and `name` as optional string fields from the top-level
/// object, and `services` as an optional array of objects each containing
/// `binding` and `service` string fields. Missing or non-string fields
/// produce default values (None, empty vec).
fn extract_wrangler_config(value: &serde_json::Value) -> WranglerConfig {
    let main = value
        .get("main")
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned());

    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned());

    let services = value
        .get("services")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let binding = item.get("binding")?.as_str()?;
                    let service = item.get("service")?.as_str()?;
                    Some(ServiceBinding {
                        binding: binding.to_owned(),
                        service: service.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    WranglerConfig {
        main,
        name,
        services,
    }
}
