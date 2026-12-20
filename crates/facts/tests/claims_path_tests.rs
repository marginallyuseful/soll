use soll_core::RootRelativePath;
use soll_facts::custom::registry::FactCollectorRegistry;

fn claimed(registry: &FactCollectorRegistry, path: &str) -> bool {
    registry.claims_path(&RootRelativePath::new(path))
}

#[test]
fn the_default_collectors_claim_the_config_files_that_they_read() {
    let registry = FactCollectorRegistry::new().with_defaults();

    for path in [
        "jest.config.ts",
        "packages/a/jest.config.json",
        "apps/web/vitest.config.mts",
        "vitest.workspace.json",
        "vite.config.ts",
        "bunfig.toml",
        "playwright.config.ts",
        "e2e/global-setup.ts",
        "postcss.config.js",
        "tailwind.config.ts",
        "tsconfig.json",
        "packages/a/tsconfig.build.json",
    ] {
        assert!(claimed(&registry, path), "{path} must be claimed");
    }
}

#[test]
fn the_default_collectors_claim_no_ordinary_source_file() {
    let registry = FactCollectorRegistry::new().with_defaults();

    for path in [
        "src/lib/index.ts",
        "tooling/base.ts",
        "src/features/page.test.ts",
        "jest.preset.js",
    ] {
        assert!(!claimed(&registry, path), "{path} must not be claimed");
    }
}

#[test]
fn an_empty_registry_claims_nothing() {
    assert!(!claimed(&FactCollectorRegistry::new(), "jest.config.ts"));
}
