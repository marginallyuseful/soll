use soll_core::config::SollConfig;
use soll_plugin::registry::PluginRegistry;

const FEATURE_VALUES: [bool; 2] = [true, false];

fn registry(toml: &str) -> PluginRegistry {
    let config = SollConfig::from_toml(toml).expect("soll.toml parses");
    PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .expect("the plugin config is valid")
}

fn collector_names(registry: &PluginRegistry) -> Vec<String> {
    registry
        .build_fact_registry()
        .collectors()
        .iter()
        .map(|collector| collector.name().to_string())
        .collect()
}

#[test]
fn bun_mock_detection_feature_in_soll_toml_loads_and_adds_no_collector() {
    for value in FEATURE_VALUES {
        let registry = registry(&format!("[plugins.bun]\nmock-detection = {value}\n"));
        let names = collector_names(&registry);

        assert!(
            registry.enabled_names().contains(&"bun"),
            "mock-detection = {value}"
        );
        assert!(
            names.iter().any(|name| name == "BunConfig"),
            "mock-detection = {value}: {names:?}"
        );
        assert!(
            !names.iter().any(|name| name == "BunMock"),
            "mock-detection = {value}: {names:?}"
        );
    }
}

#[test]
fn bun_mock_detection_feature_leaves_config_resolution_to_its_own_switch() {
    let registry = registry("[plugins.bun]\nmock-detection = true\nconfig-resolution = false\n");

    assert!(!collector_names(&registry)
        .iter()
        .any(|name| name == "BunConfig"));
}
