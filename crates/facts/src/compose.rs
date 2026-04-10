//! Config-driven fact collector composition.
//!
//! [`compose_collectors`] builds a [`FactCollectorRegistry`] from a
//! [`FilescopeConfig`]. Currently this is a thin wrapper around
//! [`FactCollectorRegistry::with_defaults`] since no config fields gate
//! individual collectors yet. The function exists as the single composition
//! point so that future config fields can toggle collectors without changing
//! callers.

use filescope_core::config::FilescopeConfig;

use crate::custom::registry::FactCollectorRegistry;

/// Builds a [`FactCollectorRegistry`] from a [`FilescopeConfig`].
///
/// Currently registers all six default collectors (JestMock, DynamicRequire,
/// ReactLazy, PhpExport, RustCfg, RustTest)
/// regardless of config values. Future config fields (e.g. a
/// `[collectors]` section) will gate individual collectors.
///
/// This is the single composition point for fact collectors — callers should
/// use this instead of calling `FactCollectorRegistry::with_defaults()` directly.
pub fn compose_collectors(_config: &FilescopeConfig) -> FactCollectorRegistry {
    FactCollectorRegistry::new().with_defaults()
}
