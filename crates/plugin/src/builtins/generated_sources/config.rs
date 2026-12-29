use serde::Deserialize;
use soll_core::plugin_config::{PluginConfig, PluginEntry};

use super::pattern::PathPattern;

pub const PLUGIN_NAME: &str = "generated-sources";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawConfig {
    #[serde(default)]
    rules: Vec<RawRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawRule {
    output: String,
    sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSourceRule {
    output: PathPattern,
    sources: Vec<PathPattern>,
}

impl GeneratedSourceRule {
    pub fn new(output: &str, sources: &[&str]) -> Result<Self, String> {
        let output_pattern =
            PathPattern::parse(output).map_err(|error| format!("output '{output}': {error}"))?;
        let mut names: Vec<&str> = output_pattern.placeholders().collect();
        names.sort_unstable();
        if let Some(repeated) = names.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(format!(
                "output '{output}': placeholder '{{{}}}' occurs more than once",
                repeated[0]
            ));
        }
        if sources.is_empty() {
            return Err(format!("output '{output}': the rule names no sources"));
        }
        let sources = sources
            .iter()
            .map(|source| {
                let pattern = PathPattern::parse(source)
                    .map_err(|error| format!("source '{source}': {error}"))?;
                let unknown = pattern
                    .placeholders()
                    .find(|name| !names.iter().any(|known| known == name))
                    .map(str::to_string);
                match unknown {
                    Some(unknown) => Err(format!(
                        "source '{source}': placeholder '{{{unknown}}}' is not in output '{output}'"
                    )),
                    None => Ok(pattern),
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            output: output_pattern,
            sources,
        })
    }

    /// The output pattern of the rule as written, without a leading `./`.
    pub fn output(&self) -> &str {
        self.output.as_str()
    }

    /// The source patterns of the rule as written, without a leading `./`.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(PathPattern::as_str)
    }

    /// Returns true when a file of `files` matches the pattern of a source of the rule.
    pub fn matches_any_source(&self, files: &[String]) -> bool {
        files.iter().any(|file| {
            self.sources
                .iter()
                .any(|source| source.captures(file).is_some())
        })
    }

    pub fn sources_for(&self, path: &str) -> Option<Vec<String>> {
        let captures = self.output.captures(path)?;
        Some(
            self.sources
                .iter()
                .filter_map(|source| source.substitute(&captures))
                .collect(),
        )
    }

    fn can_match_below(&self, directory: &str) -> bool {
        let prefix = self.output.literal_prefix();
        prefix.starts_with(directory) || directory.starts_with(prefix)
    }
}

const SVELTE_KIT_ROUTE_SOURCES: [&str; 6] = [
    "svelte.config.js",
    "src/routes/{route}/+page.ts",
    "src/routes/{route}/+page.server.ts",
    "src/routes/{route}/+layout.ts",
    "src/routes/{route}/+layout.server.ts",
    "src/routes/{route}/+server.ts",
];

const SVELTE_KIT_ROOT_SOURCES: [&str; 6] = [
    "svelte.config.js",
    "src/routes/+page.ts",
    "src/routes/+page.server.ts",
    "src/routes/+layout.ts",
    "src/routes/+layout.server.ts",
    "src/routes/+server.ts",
];

const BUILTIN_RULES: [(&str, &[&str]); 5] = [
    ("src/routes/{route}/$types", &SVELTE_KIT_ROUTE_SOURCES),
    ("src/routes/$types", &SVELTE_KIT_ROOT_SOURCES),
    (
        ".nuxt/eslint.config.mjs",
        &["nuxt.config.ts", "nuxt.config.js"],
    ),
    ("generated/prisma", &["prisma/schema.prisma"]),
    ("generated/prisma/{file}", &["prisma/schema.prisma"]),
];

fn builtin_rules() -> Vec<GeneratedSourceRule> {
    let valid = "a built-in rule is valid";
    BUILTIN_RULES
        .iter()
        .flat_map(|(output, sources)| {
            let in_app: Vec<String> = sources
                .iter()
                .map(|source| format!("{{app}}/{source}"))
                .collect();
            let in_app: Vec<&str> = in_app.iter().map(String::as_str).collect();
            [
                GeneratedSourceRule::new(output, sources).expect(valid),
                GeneratedSourceRule::new(&format!("{{app}}/{output}"), &in_app).expect(valid),
            ]
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedSourcesConfig {
    rules: Vec<GeneratedSourceRule>,
}

impl GeneratedSourcesConfig {
    pub fn new(rules: Vec<GeneratedSourceRule>) -> Self {
        Self { rules }
    }

    pub fn builtin() -> Self {
        Self {
            rules: builtin_rules(),
        }
    }

    pub fn with_rules_of(mut self, other: Self) -> Self {
        self.rules.extend(other.rules);
        self
    }

    pub fn from_toml(value: &toml::Value) -> Result<Self, String> {
        let raw: RawConfig = value
            .clone()
            .try_into()
            .map_err(|error| format!("{error}"))?;
        let rules = raw
            .rules
            .iter()
            .map(|rule| {
                let sources: Vec<&str> = rule.sources.iter().map(String::as_str).collect();
                GeneratedSourceRule::new(&rule.output, &sources)
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self { rules })
    }

    pub fn from_plugin_config(config: &PluginConfig) -> Result<Option<Self>, String> {
        match config.plugins.get(PLUGIN_NAME) {
            Some(PluginEntry::Opaque(value)) => Self::from_toml(value).map(Some),
            Some(PluginEntry::Features(features)) if !features.is_empty() => Err(format!(
                "unknown key '{}'",
                features.keys().next().map(String::as_str).unwrap_or("")
            )),
            Some(PluginEntry::Enabled(_)) | Some(PluginEntry::Features(_)) | None => Ok(None),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn can_match_below(&self, directory: &str) -> bool {
        self.rules
            .iter()
            .any(|rule| rule.can_match_below(directory))
    }

    pub fn sources_for(&self, path: &str) -> Option<Vec<String>> {
        let mut matched = false;
        let mut sources: Vec<String> = Vec::new();
        for rule_sources in self.rules.iter().filter_map(|rule| rule.sources_for(path)) {
            matched = true;
            for source in rule_sources {
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
        matched.then_some(sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: &str = "packages/proto/src/generated/{path}_pb.ts";
    const SCHEMA: &str = "proto/{path}.proto";
    const GENERATOR: &str = "packages/proto/scripts/generate.mjs";

    fn config(text: &str) -> Result<GeneratedSourcesConfig, String> {
        let value: toml::Value = toml::from_str(text).expect("valid TOML");
        GeneratedSourcesConfig::from_toml(&value)
    }

    #[test]
    fn generated_sources_config_reads_the_rules_of_the_section() {
        let parsed = config(&format!(
            r#"rules = [{{ output = "{OUTPUT}", sources = ["{SCHEMA}", "{GENERATOR}"] }}]"#
        ));

        assert_eq!(
            parsed,
            Ok(GeneratedSourcesConfig::new(vec![GeneratedSourceRule::new(
                OUTPUT,
                &[SCHEMA, GENERATOR]
            )
            .expect("a valid rule")]))
        );
    }

    #[test]
    fn generated_sources_config_substitutes_the_sources_of_a_matching_output() {
        let rule = GeneratedSourceRule::new(OUTPUT, &[SCHEMA, GENERATOR]).expect("a valid rule");

        assert_eq!(
            rule.sources_for("packages/proto/src/generated/acme/file/v1/file_pb.ts"),
            Some(vec![
                "proto/acme/file/v1/file.proto".to_string(),
                GENERATOR.to_string()
            ])
        );
        assert_eq!(rule.sources_for("packages/proto/src/index.ts"), None);
    }

    #[test]
    fn generated_sources_config_joins_the_sources_of_all_matching_rules() {
        let rules = GeneratedSourcesConfig::new(vec![
            GeneratedSourceRule::new(OUTPUT, &[SCHEMA, GENERATOR]).expect("a valid rule"),
            GeneratedSourceRule::new(
                "packages/proto/src/generated/{path}.ts",
                &[GENERATOR, "buf.gen.yaml"],
            )
            .expect("a valid rule"),
        ]);

        assert_eq!(
            rules.sources_for("packages/proto/src/generated/acme/file_pb.ts"),
            Some(vec![
                "proto/acme/file.proto".to_string(),
                GENERATOR.to_string(),
                "buf.gen.yaml".to_string()
            ])
        );
        assert_eq!(rules.sources_for("packages/ui/src/index.ts"), None);
    }

    #[test]
    fn generated_sources_config_limits_the_rules_to_directories_near_the_output() {
        let rules = GeneratedSourcesConfig::new(vec![
            GeneratedSourceRule::new(OUTPUT, &[SCHEMA]).expect("a valid rule")
        ]);

        assert!(rules.can_match_below("packages/proto"));
        assert!(rules.can_match_below("packages/proto/src/generated/acme"));
        assert!(!rules.can_match_below("packages/ui"));
    }

    #[test]
    fn generated_sources_config_rejects_a_source_placeholder_that_the_output_lacks() {
        assert_eq!(
            GeneratedSourceRule::new(OUTPUT, &["proto/{name}.proto"]),
            Err(format!(
                "source 'proto/{{name}}.proto': placeholder '{{name}}' is not in output '{OUTPUT}'"
            ))
        );
    }

    #[test]
    fn generated_sources_config_rejects_a_repeated_output_placeholder() {
        assert_eq!(
            GeneratedSourceRule::new("generated/{name}/{name}.ts", &["proto/{name}.proto"]),
            Err(
                "output 'generated/{name}/{name}.ts': placeholder '{name}' occurs more than once"
                    .to_string()
            )
        );
    }

    #[test]
    fn generated_sources_config_rejects_a_rule_without_sources() {
        assert_eq!(
            GeneratedSourceRule::new(OUTPUT, &[]),
            Err(format!("output '{OUTPUT}': the rule names no sources"))
        );
    }

    #[test]
    fn generated_sources_config_rejects_an_unknown_key() {
        let parsed = config(&format!(
            r#"rules = [{{ output = "{OUTPUT}", source = ["{SCHEMA}"] }}]"#
        ));

        assert!(parsed.is_err(), "{parsed:?}");
    }

    #[test]
    fn generated_sources_config_is_absent_without_the_section() {
        assert_eq!(
            GeneratedSourcesConfig::from_plugin_config(&PluginConfig::default()),
            Ok(None)
        );
    }

    #[test]
    fn generated_sources_config_is_read_from_the_plugins_table() {
        let plugins: PluginConfig = toml::from_str(&format!(
            r#"[generated-sources]
rules = [{{ output = "{OUTPUT}", sources = ["{SCHEMA}"] }}]"#
        ))
        .expect("a plugins table");

        assert_eq!(
            GeneratedSourcesConfig::from_plugin_config(&plugins),
            Ok(Some(GeneratedSourcesConfig::new(vec![
                GeneratedSourceRule::new(OUTPUT, &[SCHEMA]).expect("a valid rule")
            ])))
        );
    }

    #[test]
    fn a_rule_matches_a_source_when_a_file_fits_one_source_pattern() {
        let rule = GeneratedSourceRule::new(OUTPUT, &[SCHEMA, GENERATOR]).expect("a valid rule");
        let files =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };

        assert!(rule.matches_any_source(&files(&["proto/a/b.proto"])));
        assert!(rule.matches_any_source(&files(&[GENERATOR])));
        assert!(!rule.matches_any_source(&files(&["other/a.proto", "proto/a.txt"])));
        assert!(!rule.matches_any_source(&[]));
    }
}
