use soll_core::config::SollConfig;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_plugin::registry::PluginRegistry;

#[test]
fn plugin_registry_has_the_fact_fingerprint_of_the_default_registry() {
    let config = SollConfig::default();
    let plugin = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .expect("the default plugin section is valid");
    let defaults = FactCollectorRegistry::new().with_defaults();
    assert_eq!(
        plugin.build_fact_registry().fingerprint(),
        defaults.fingerprint()
    );
}
