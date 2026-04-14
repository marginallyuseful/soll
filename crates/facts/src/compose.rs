//! Config-driven fact collector composition.
//!
//! [`compose_collectors`] builds a [`FactCollectorRegistry`] from a
//! [`SollConfig`]. Currently this is a thin wrapper around
//! [`FactCollectorRegistry::with_defaults`] since no config fields gate
//! individual collectors yet. The function exists as the single composition
//! point so that future config fields can toggle collectors without changing
//! callers.

use soll_core::config::SollConfig;

use crate::custom::registry::FactCollectorRegistry;

/// Builds a [`FactCollectorRegistry`] from a [`SollConfig`].
///
/// Currently registers all nine default collectors (JestMock, JestConfig,
/// DynamicRequire, ReactLazy, PhpExport, RustCfg, RustTest, RustMacroUse,
/// RustVisibility) regardless of config values. Future config fields (e.g. a
/// `[collectors]` section) will gate individual collectors.
///
/// This is the single composition point for fact collectors — callers should
/// use this instead of calling `FactCollectorRegistry::with_defaults()` directly.
pub fn compose_collectors(_config: &SollConfig) -> FactCollectorRegistry {
    FactCollectorRegistry::new().with_defaults()
}
