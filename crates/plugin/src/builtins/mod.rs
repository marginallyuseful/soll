//! Built-in plugins that ship with soll.
//!
//! Each module wraps existing fact collectors and reducers behind the
//! [`Plugin`](crate::traits::Plugin) trait. The plugins do not contain any
//! analysis logic themselves -- they simply declare which collectors and
//! reducers belong together and which features gate them.

pub mod bun;
pub mod css_pipeline;
mod cycle_baseline;
pub mod dynamic_imports;
pub mod generated;
pub mod generated_sources;
pub mod gha;
pub mod jest;
pub mod kotlin;
pub mod php;
pub mod playwright_config;
pub mod pytest;
pub mod python;
pub mod python_cycles;
pub mod rust;
pub mod ts_cycles;
pub mod tsconfig_dep;
pub mod vite_config;
pub mod vitest;

use crate::traits::Plugin;

/// Returns all built-in plugins in the standard registration order.
///
/// Language-specific plugins (kotlin, php, rust, gha, python) are registered first
/// because their specifier reducers must run before framework-specific ones.
/// This matches the previous `compose_pipeline()` ordering.
/// The pytest plugin follows the python plugin, so its edges come after the import edges.
pub fn default_plugins() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(kotlin::KotlinPlugin),
        Box::new(php::PhpPlugin),
        Box::new(rust::RustPlugin),
        Box::new(gha::GhaPlugin),
        Box::new(python::PythonPlugin),
        Box::new(pytest::PytestPlugin),
        Box::new(jest::JestPlugin),
        Box::new(vitest::VitestPlugin),
        Box::new(bun::BunPlugin),
        Box::new(vite_config::ViteConfigPlugin),
        Box::new(css_pipeline::CssPipelinePlugin),
        Box::new(playwright_config::PlaywrightConfigPlugin),
        Box::new(tsconfig_dep::TsconfigDepPlugin),
        Box::new(dynamic_imports::DynamicImportsPlugin),
        Box::new(generated::GeneratedPlugin::new()),
        Box::new(generated_sources::GeneratedSourcesPlugin::new()),
        Box::new(python_cycles::PythonCyclesPlugin),
        Box::new(ts_cycles::TsCyclesPlugin::new()),
    ]
}
