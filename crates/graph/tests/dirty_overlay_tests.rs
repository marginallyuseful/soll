use soll_graph::dirty_overlay::is_config_input;

#[test]
fn config_inputs_are_recognized_by_name() {
    for path in [
        "package.json",
        "packages/a/tsconfig.json",
        "tsconfig.base.json",
        "jsconfig.json",
        "yarn.lock",
        "bun.lock",
        "pnpm-lock.yaml",
        "soll.toml",
        "BUILD",
        "BUILD.bazel",
        "MODULE.bazel",
        "WORKSPACE",
        ".gitignore",
        "jest.config.ts",
        "apps/web/vitest.config.mts",
        "vite.config.ts",
        "bunfig.toml",
        "playwright.config.ts",
        "e2e/global-setup.ts",
        "jest.preset.js",
        "postcss.config.js",
        "tailwind.config.ts",
    ] {
        assert!(is_config_input(path), "{path} must be a config input");
    }
}

#[test]
fn ordinary_sources_are_not_config_inputs() {
    for path in [
        "public/app/core/utils/explore.ts",
        "src/lib/index.ts",
        "src/app/main.tsx",
        "src/features/page.test.ts",
    ] {
        assert!(!is_config_input(path), "{path} must not be a config input");
    }
}
