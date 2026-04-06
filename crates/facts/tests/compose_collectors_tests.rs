//! Tests for config-driven fact collector composition.

mod compose_collectors {
    use filescope_core::config::FilescopeConfig;
    use filescope_facts::compose::compose_collectors;

    #[test]
    fn default_config_registers_three_collectors() {
        let cfg = FilescopeConfig::default();
        let registry = compose_collectors(&cfg);
        assert_eq!(
            registry.collectors().len(),
            3,
            "default config should register 3 collectors"
        );
    }

    #[test]
    fn default_config_includes_jest_mock() {
        let cfg = FilescopeConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"JestMock"),
            "should include JestMock: {names:?}"
        );
    }

    #[test]
    fn default_config_includes_dynamic_require() {
        let cfg = FilescopeConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"DynamicRequire"),
            "should include DynamicRequire: {names:?}"
        );
    }

    #[test]
    fn default_config_includes_react_lazy() {
        let cfg = FilescopeConfig::default();
        let registry = compose_collectors(&cfg);
        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(
            names.contains(&"ReactLazy"),
            "should include ReactLazy: {names:?}"
        );
    }

    #[test]
    fn registry_is_not_empty() {
        let cfg = FilescopeConfig::default();
        let registry = compose_collectors(&cfg);
        assert!(!registry.is_empty());
    }
}
