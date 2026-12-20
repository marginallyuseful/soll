use soll_core::plugin_config::{PluginConfig, PluginEntry};
use soll_graph::dirty_overlay::{is_config_annotation, CONFIG_ANNOTATION_KEYS};
use soll_plugin::builtins::generated::collector::GENERATED_HEADER;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::reducer::GENERATED;
use soll_plugin::builtins::generated::GeneratedPlugin;
use soll_plugin::builtins::generated_sources::reducer::GENERATED_OUTPUT;
use soll_plugin::registry::PluginRegistry;

fn generated_with_files() -> GeneratedPlugin {
    GeneratedPlugin::new().with_config(GeneratedConfig {
        files: vec!["dist/*.js".to_owned()],
    })
}

fn plugin_config(entries: &[(&str, PluginEntry)]) -> PluginConfig {
    PluginConfig {
        plugins: entries
            .iter()
            .map(|(name, entry)| ((*name).to_owned(), entry.clone()))
            .collect(),
    }
}

fn rules_entry(rules: &str) -> PluginEntry {
    PluginEntry::Opaque(toml::from_str(rules).expect("valid TOML"))
}

const ONE_RULE: &str =
    r#"rules = [{ output = "src/gen/{path}.ts", sources = ["schema/{path}.json"] }]"#;

#[test]
fn the_default_plugins_read_no_other_file() {
    assert!(!PluginRegistry::new().with_defaults().reads_other_files());
}

#[test]
fn a_generated_plugin_without_a_config_reads_no_other_file() {
    let registry = PluginRegistry::new()
        .with_defaults()
        .replace(GeneratedPlugin::new());

    assert!(!registry.reads_other_files());
}

#[test]
fn a_generated_plugin_with_files_reads_other_files() {
    let registry = PluginRegistry::new()
        .with_defaults()
        .replace(generated_with_files());

    assert!(registry.reads_other_files());
}

#[test]
fn a_disabled_generated_plugin_reads_no_other_file() {
    let config = plugin_config(&[("generated", PluginEntry::Enabled(false))]);
    let registry = PluginRegistry::new()
        .with_defaults()
        .replace(generated_with_files())
        .with_config(&config)
        .expect("a valid config");

    assert!(!registry.reads_other_files());
}

#[test]
fn a_generated_sources_rule_reads_other_files() {
    let config = plugin_config(&[("generated-sources", rules_entry(ONE_RULE))]);
    let registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config)
        .expect("a valid config");

    assert!(registry.reads_other_files());
}

#[test]
fn a_generated_sources_section_without_rules_reads_no_other_file() {
    let config = plugin_config(&[("generated-sources", rules_entry("rules = []"))]);
    let registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config)
        .expect("a valid config");

    assert!(!registry.reads_other_files());
}

#[test]
fn the_config_annotation_keys_name_the_annotations_of_the_generated_plugins() {
    for name in [GENERATED.name, GENERATED_HEADER.name, GENERATED_OUTPUT.name] {
        assert!(is_config_annotation(name), "{name}");
        assert!(CONFIG_ANNOTATION_KEYS.contains(&name), "{name}");
    }
}
