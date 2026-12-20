//! Tests for config-driven fact collector composition.

mod compose_collectors {
    use soll_core::config::SollConfig;
    use soll_facts::compose::compose_collectors;

    #[test]
    fn default_config_registers_seventeen_collectors() {
        let cfg = SollConfig::default();
        let registry = compose_collectors(&cfg);
        assert_eq!(
            registry.collectors().len(),
            17,
            "default config should register 17 collectors"
        );
    }

    #[test]
    fn default_config_includes_jest_mock() {
        let cfg = SollConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"JestMock"),
            "should include JestMock: {names:?}"
        );
    }

    #[test]
    fn default_config_includes_dynamic_require() {
        let cfg = SollConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"DynamicRequire"),
            "should include DynamicRequire: {names:?}"
        );
    }

    #[test]
    fn default_config_includes_react_lazy() {
        let cfg = SollConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"ReactLazy"),
            "should include ReactLazy: {names:?}"
        );
    }

    #[test]
    fn registry_is_not_empty() {
        let cfg = SollConfig::default();
        let registry = compose_collectors(&cfg);
        assert!(!registry.is_empty());
    }
}
