use soll_cli::trace_audit::{miss_class, MissClass, TraceKind};

fn class_of_read(path: &str) -> MissClass {
    miss_class(path, &[TraceKind::Read])
}

#[test]
fn a_directory_listing_is_discovery_whatever_the_name() {
    assert_eq!(
        miss_class("vitest.config.ts", &[TraceKind::Readdir]),
        MissClass::Discovery
    );
    assert_eq!(
        miss_class("test", &[TraceKind::Readdir]),
        MissClass::Discovery
    );
}

#[test]
fn a_package_manifest_and_each_lockfile_are_config() {
    for path in [
        "package.json",
        "packages/server/package.json",
        "node_modules/dep/package.json",
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lock",
    ] {
        assert_eq!(class_of_read(path), MissClass::Config, "{path}");
    }
}

#[test]
fn a_test_runner_config_is_config_even_when_the_loader_loads_it_as_a_module() {
    for path in [
        "vitest.config.ts",
        "packages/server/vitest.config.mts",
        "jest.config.cjs",
        "playwright.config.js",
        "babel.config.json",
        "tsconfig.json",
        "tsconfig.build.json",
        "bunfig.toml",
        ".mocharc.json",
        "vitest.workspace.ts",
    ] {
        assert_eq!(class_of_read(path), MissClass::Config, "{path}");
        assert_eq!(
            miss_class(path, &[TraceKind::Module, TraceKind::Read]),
            MissClass::Config,
            "{path}"
        );
    }
}

#[test]
fn a_loaded_module_or_a_source_file_is_module() {
    assert_eq!(
        miss_class("src/b.mjs", &[TraceKind::Module, TraceKind::Read]),
        MissClass::Module
    );
    assert_eq!(
        miss_class("src/helper.cts", &[TraceKind::Read]),
        MissClass::Module
    );
    assert_eq!(
        miss_class("src/widget.tsx", &[TraceKind::Read]),
        MissClass::Module
    );
    assert_eq!(
        miss_class("src/data.generated", &[TraceKind::Module]),
        MissClass::Module
    );
}

#[test]
fn any_other_file_is_data() {
    for path in ["fixtures/input.txt", "snapshots/a.snap", "src/schema.json"] {
        assert_eq!(class_of_read(path), MissClass::Data, "{path}");
    }
}
