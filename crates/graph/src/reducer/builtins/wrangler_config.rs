//! SpecifierReducer that resolves `cloudflare:*` import specifiers.
//!
//! Handles three categories of `cloudflare:` specifiers:
//!
//! - `cloudflare:workers` — resolved to the worker entry point declared in the
//!   nearest `wrangler.toml`/`wrangler.jsonc` file's `main` field.
//! - `cloudflare:test` — mapped to the external package
//!   `@cloudflare/vitest-pool-workers`.
//! - Other `cloudflare:*` — treated as external packages with the full specifier
//!   as the package name (e.g. `cloudflare:sockets`).
//!
//! Non-`cloudflare:` specifiers are skipped so later reducers can handle them.

use std::path::Path;

use soll_core::path::RootRelativePath;
use soll_core::{Diagnostic, ErrorCode, FileId};
use soll_facts::custom::wrangler_config::WranglerConfig;
use soll_resolver::extension_probing::{
    probe_extensions, probe_extensions_with_index, probe_extensions_with_set,
};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Prefix for all Cloudflare-specific import specifiers.
const CLOUDFLARE_PREFIX: &str = "cloudflare:";

/// Resolves `cloudflare:workers` specifiers to the worker entry point
/// declared in wrangler.toml.
///
/// Specifier dispatch:
/// - `cloudflare:workers` — resolve to main field from wrangler config — Resolved
/// - `cloudflare:test` — External { package_name: "@cloudflare/vitest-pool-workers" }
/// - `cloudflare:*` (other) — External { package_name: format!("cloudflare:{suffix}") }
/// - non-cloudflare specifiers — Skip
#[derive(Debug)]
pub struct WranglerConfigReducer;

impl SpecifierReducer for WranglerConfigReducer {
    /// Returns the human-readable name for timing output.
    fn name(&self) -> &str {
        "WranglerConfig"
    }

    /// Wrangler config resolution depends on annotations from config files
    /// across the workspace, so results must be invalidated globally.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::Global
    }

    /// Attempt to resolve a `cloudflare:*` specifier.
    ///
    /// For `cloudflare:workers`, finds the nearest wrangler config by scanning
    /// all facts with `"wrangler_config"` annotations and picking the one whose
    /// path is the longest prefix of `from_file`. Then resolves the `main` field
    /// relative to the config file's directory and probes extensions to find the
    /// actual file on disk.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let suffix = match specifier.strip_prefix(CLOUDFLARE_PREFIX) {
            Some(s) => s,
            None => return SpecifierResolution::Skip,
        };

        match suffix {
            "test" => SpecifierResolution::External {
                package_name: "@cloudflare/vitest-pool-workers".to_owned(),
            },
            "workers" => resolve_cloudflare_workers(from_file, ctx),
            _ => SpecifierResolution::External {
                package_name: specifier.to_owned(),
            },
        }
    }
}

/// Resolves `cloudflare:workers` by finding the nearest wrangler config and
/// its `main` entry point.
///
/// Steps:
/// 1. Scan all facts for `"wrangler_config"` annotations.
/// 2. Find the config whose path is the longest ancestor-directory prefix of
///    `from_file` (nearest wrangler config).
/// 3. Read the `main` field from that config.
/// 4. Resolve the entry point path relative to the config file's directory.
/// 5. Probe extensions to find the actual file in the file set or VFS.
fn resolve_cloudflare_workers(
    from_file: &Path,
    ctx: &mut ReducerContext<'_>,
) -> SpecifierResolution {
    let from_str = from_file.to_string_lossy();

    // Collect all (config_path, WranglerConfig) pairs from facts.
    let mut configs: Vec<(&str, WranglerConfig)> = Vec::new();
    for (_file_id, fact) in ctx.facts.iter() {
        if let Some(config) = fact.annotations.get::<WranglerConfig>("wrangler_config") {
            configs.push((fact.path.as_str(), config));
        }
    }

    if configs.is_empty() {
        ctx.diagnostics.push(
            Diagnostic::new(
                ErrorCode::WranglerConfigMissing,
                format!(
                    "no wrangler config found for `cloudflare:workers` import in {}",
                    from_str
                ),
            )
            .with_file(from_str.into_owned()),
        );
        return SpecifierResolution::Unresolved;
    }

    // Find the nearest config: the one whose directory is the longest prefix
    // of `from_file`. For root-level configs (empty dir prefix), this acts as
    // a fallback when no nested config matches.
    let nearest = configs
        .iter()
        .filter_map(|(config_path, config)| {
            let config_dir = Path::new(config_path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            // Check that from_file is under this config's directory.
            // Empty config_dir (root-level) matches everything.
            if config_dir.is_empty() || from_str.starts_with(&format!("{config_dir}/")) {
                Some((config_dir.len(), config_path, config))
            } else {
                None
            }
        })
        .max_by_key(|(dir_len, _, _)| *dir_len);

    let (_, config_path, config) = match nearest {
        Some(t) => t,
        None => {
            ctx.diagnostics.push(
                Diagnostic::new(
                    ErrorCode::WranglerConfigMissing,
                    format!(
                        "no wrangler config found for `cloudflare:workers` import in {}",
                        from_str
                    ),
                )
                .with_file(from_str.into_owned()),
            );
            return SpecifierResolution::Unresolved;
        }
    };

    // Read the `main` field from the config.
    let main_field = match &config.main {
        Some(m) => m,
        None => {
            ctx.diagnostics.push(
                Diagnostic::new(
                    ErrorCode::WranglerMainMissing,
                    format!("wrangler config {} has no `main` field", config_path),
                )
                .with_file(config_path.to_string()),
            );
            return SpecifierResolution::Unresolved;
        }
    };

    // Resolve entry point relative to the config file's directory.
    let config_dir = Path::new(config_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let entry_rel = if config_dir.is_empty() {
        main_field.clone()
    } else {
        format!("{config_dir}/{main_field}")
    };

    // Try to find the entry point file via extension probing.
    if let Some(file_id) = probe_entry_point(&entry_rel, ctx) {
        return SpecifierResolution::Resolved { file_id };
    }

    // Entry point file not found.
    ctx.diagnostics.push(
        Diagnostic::new(
            ErrorCode::WranglerEntryUnresolved,
            format!(
                "wrangler config {} entry point `{}` could not be resolved",
                config_path, main_field
            ),
        )
        .with_file(config_path.to_string()),
    );
    SpecifierResolution::Unresolved
}

/// Probes for the entry point file using the extension index, file set, or VFS.
///
/// First tries an exact match (the path as-is), then falls back to extension
/// probing. Uses the same preference order as `TsconfigPathsReducer`:
/// extension index > file set > VFS stat.
fn probe_entry_point(entry_rel: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
    // Try exact match first (entry already has extension).
    if let Some(idx) = ctx.extension_index {
        if let Some(resolved) = probe_extensions_with_index(entry_rel, idx) {
            return Some(FileId::new(ctx.interner.intern(resolved)));
        }
    } else if let Some(set) = ctx.file_set {
        if set.contains(entry_rel) {
            return Some(FileId::new(ctx.interner.intern(entry_rel)));
        }
        if let Some(resolved) = probe_extensions_with_set(entry_rel, set) {
            return Some(FileId::new(ctx.interner.intern(&resolved)));
        }
    } else {
        // VFS fallback
        let abs_path = ctx.root.join(entry_rel);
        if ctx.vfs.is_file(&abs_path) {
            return Some(FileId::new(ctx.interner.intern(entry_rel)));
        }
        if let Some(resolved_path) = probe_extensions(&abs_path, ctx.vfs) {
            if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
                return Some(FileId::from_root_relative(&rel, ctx.interner));
            }
        }
    }
    None
}
