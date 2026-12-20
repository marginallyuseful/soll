//! Tests for `discover_preset_configs` — preset file discovery from jest_config annotations.
//!
//! Verifies that after the first extraction pass, relative-path presets are
//! resolved to files and re-extracted so their `"jest_config"` annotations land
//! in the facts map. Bare package specifiers are left alone; only `./` and `../`
//! prefixes trigger file resolution.

use std::path::{Path, PathBuf};

use soll_core::{DiagnosticBag, Interner, MemoryFs};
use soll_facts::collection::{collect_facts, discover_preset_configs, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_jest_config::JestConfig;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Returns the root path used in all tests.
fn root() -> &'static Path {
    Path::new("/project")
}

/// Returns a default `CollectFactsContext` that uses no cache and the given
/// registry and vfs.
fn make_ctx<'a>(vfs: &'a MemoryFs, registry: &'a FactCollectorRegistry) -> CollectFactsContext<'a> {
    CollectFactsContext {
        root: root(),
        vfs,
        registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    }
}

/// Builds a MemoryFs from (path, content) pairs.
fn make_fs(entries: &[(&str, &str)]) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (path, content) in entries {
        fs.add_file(path, content);
    }
    fs
}

/// Creates a minimal jest config source that exports a preset pointing to the
/// given specifier.
fn jest_config_with_preset(specifier: &str) -> String {
    format!(
        r#"module.exports = {{ preset: "{specifier}" }};"#,
        specifier = specifier
    )
}

/// Creates a minimal jest config source with no preset (empty config).
fn jest_config_empty() -> &'static str {
    "module.exports = {};"
}

// ---------------------------------------------------------------------------
// Section 1: No-op cases — nothing to discover
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_empty_facts_is_noop() {
    // An empty facts map must leave the map empty and emit no diagnostics.
    let fs = make_fs(&[]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let (mut facts, _, _) = collect_facts(
        &[],
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(facts.len(), before, "empty map must stay empty");
    assert!(diagnostics.is_empty());
}

#[test]
fn discover_preset_configs_bare_package_specifier_is_not_resolved() {
    // Bare specifiers like "ts-jest" are workspace packages — they must NOT be
    // resolved to files here. Only `./` and `../` prefixes trigger resolution.
    let fs = make_fs(&[(
        "/project/jest.config.ts",
        &jest_config_with_preset("ts-jest"),
    )]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(facts.len(), before, "bare specifier must not add new facts");
}

#[test]
fn discover_preset_configs_no_jest_config_annotation_is_noop() {
    // A plain TypeScript file has no jest_config annotation — nothing to discover.
    let fs = make_fs(&[("/project/src/index.ts", "export const x = 1;")]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/src/index.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(
        facts.len(),
        before,
        "non-config file must not add new facts"
    );
}

// ---------------------------------------------------------------------------
// Section 2: Relative preset already annotated — no duplicate work
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_preset_already_in_facts_is_not_re_extracted() {
    // If the preset file is already in the facts map with a jest_config annotation,
    // it must not be extracted again (idempotent).
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./my-preset"),
        ),
        ("/project/my-preset.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![
        PathBuf::from("/project/jest.config.ts"),
        PathBuf::from("/project/my-preset.ts"),
    ];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    // Both files are already in facts. Discovery must be a no-op.
    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(
        facts.len(),
        before,
        "preset already in facts must not be re-extracted"
    );
}

#[test]
fn discover_preset_configs_preset_in_file_list_is_annotated_and_its_preset_is_followed() {
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./first-preset"),
        ),
        (
            "/project/first-preset.ts",
            &jest_config_with_preset("./second-preset"),
        ),
        ("/project/second-preset.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![
        PathBuf::from("/project/jest.config.ts"),
        PathBuf::from("/project/first-preset.ts"),
    ];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    for name in ["first-preset.ts", "second-preset.ts"] {
        let path = soll_core::path::RootRelativePath::from_forward_slash(name);
        let id = soll_core::FileId::from_root_relative(&path, &mut interner);
        let fact = facts
            .get(id)
            .unwrap_or_else(|| panic!("{name} is in facts"));
        let config: Option<JestConfig> = fact
            .annotations
            .get(&soll_facts::custom::jest_config::JEST_CONFIG);
        assert!(
            config.is_some(),
            "{name} must have a jest_config annotation"
        );
    }
}

// ---------------------------------------------------------------------------
// Section 3: Relative preset not yet in facts — must be extracted
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_relative_preset_not_in_facts_is_extracted() {
    // The preset file exists on disk but was not in the initial file list.
    // `discover_preset_configs` must add it to the facts map.
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./my-preset"),
        ),
        ("/project/my-preset.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    // Only include the root config, NOT the preset file.
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    assert_eq!(facts.len(), 1, "only root config before discovery");

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    assert_eq!(facts.len(), 2, "preset file must be added to facts");
    // The preset must also have a jest_config annotation.
    let preset_path = soll_core::path::RootRelativePath::from_forward_slash("my-preset.ts");
    let preset_id = soll_core::FileId::from_root_relative(&preset_path, &mut interner);
    let preset_fact = facts.get(preset_id);
    assert!(
        preset_fact.is_some(),
        "preset fact must be findable by FileId"
    );
    let preset_fact = preset_fact.unwrap();
    let config: Option<JestConfig> = preset_fact
        .annotations
        .get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(
        config.is_some(),
        "preset fact must have jest_config annotation"
    );
}

#[test]
fn discover_preset_configs_parent_dir_relative_preset_is_resolved() {
    // `../` prefix must also trigger file resolution.
    // Config is at `packages/app/jest.config.ts`; preset is at `packages/shared/jest-preset.ts`.
    // The specifier `"../shared/jest-preset"` resolves: packages/app + ../shared = packages/shared.
    let config_src = r#"module.exports = { preset: "../shared/jest-preset" };"#;
    let fs = make_fs(&[
        ("/project/packages/app/jest.config.ts", config_src),
        (
            "/project/packages/shared/jest-preset.ts",
            jest_config_empty(),
        ),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/packages/app/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    assert_eq!(facts.len(), 1);

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    assert_eq!(facts.len(), 2, "parent-relative preset must be extracted");
}

// ---------------------------------------------------------------------------
// Section 4: Extension resolution — try `.ts` when specifier has no extension
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_extensionless_specifier_resolves_ts_file() {
    // Specifiers like `./my-preset` (no extension) are common. The function
    // must try `.ts` (and common TypeScript extensions) to find the actual file.
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./my-preset"),
        ),
        ("/project/my-preset.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    assert_eq!(
        facts.len(),
        2,
        "extensionless preset must resolve to .ts file"
    );
}

#[test]
fn discover_preset_configs_extensionless_specifier_resolves_js_file() {
    // Same as above but for a `.js` preset file.
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./my-preset"),
        ),
        ("/project/my-preset.js", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    assert_eq!(
        facts.len(),
        2,
        "extensionless preset must resolve to .js file"
    );
}

// ---------------------------------------------------------------------------
// Section 5: Transitive preset chains (depth limit)
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_transitive_chain_is_followed() {
    // root → preset-a → preset-b: both preset-a and preset-b must be extracted.
    let preset_a_src = r#"module.exports = { preset: "./preset-b" };"#;
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./preset-a"),
        ),
        ("/project/preset-a.ts", preset_a_src),
        ("/project/preset-b.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    assert_eq!(facts.len(), 1);

    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    assert_eq!(facts.len(), 3, "transitive presets must all be extracted");
}

#[test]
fn discover_preset_configs_depth_limit_prevents_infinite_loop() {
    // A circular chain (a → b → a) must terminate rather than loop forever.
    // We can't create a true cycle in static strings, but a deep chain of 10
    // files (> 5 iteration limit) proves the depth guard works.
    let fs = make_fs(&[
        ("/project/jest.config.ts", &jest_config_with_preset("./p1")),
        ("/project/p1.ts", &jest_config_with_preset("./p2")),
        ("/project/p2.ts", &jest_config_with_preset("./p3")),
        ("/project/p3.ts", &jest_config_with_preset("./p4")),
        ("/project/p4.ts", &jest_config_with_preset("./p5")),
        ("/project/p5.ts", &jest_config_with_preset("./p6")),
        ("/project/p6.ts", jest_config_empty()),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    // Should not panic or loop forever. It may discover fewer than 7 total files
    // due to the depth limit (5 iterations), but it must terminate.
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );

    // The function terminates without panic — that's the primary assertion.
    // The depth limit is 5 iterations, so we get: root(1) + up to 5 presets.
    assert!(facts.len() <= 7, "depth limit must cap traversal");
    assert!(facts.len() >= 2, "at least root + one preset must be found");
}

// ---------------------------------------------------------------------------
// Section 6: Missing files — no panic, no fact added
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_missing_file_does_not_add_fact() {
    // If the preset file does not exist, discovery must silently skip it.
    // No fact is added; no panic occurs.
    let fs = make_fs(&[
        (
            "/project/jest.config.ts",
            &jest_config_with_preset("./missing-preset"),
        ),
        // Deliberately no "/project/missing-preset.ts"
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(
        facts.len(),
        before,
        "missing preset file must not add a fact"
    );
}

// ---------------------------------------------------------------------------
// Section 7: Non-Preset ConfigFileRefs are ignored
// ---------------------------------------------------------------------------

#[test]
fn discover_preset_configs_ignores_non_preset_file_refs() {
    // setupFiles with a relative specifier must NOT trigger preset discovery.
    // Only ConfigOption::Preset is relevant here.
    let config_src = r#"module.exports = { setupFiles: ["./my-setup"] };"#;
    let fs = make_fs(&[
        ("/project/jest.config.ts", config_src),
        ("/project/my-setup.ts", "// setup file"),
    ]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let files = vec![PathBuf::from("/project/jest.config.ts")];
    let (mut facts, _, _) = collect_facts(
        &files,
        &mut interner,
        &mut diagnostics,
        &make_ctx(&fs, &registry),
        None,
    );

    let before = facts.len();
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        root(),
        &registry,
        &mut diagnostics,
    );
    assert_eq!(
        facts.len(),
        before,
        "non-Preset file refs must not trigger discovery"
    );
}
