//! Layer 4 integration tests against public OSS repositories.
//!
//! All tests in this file are `#[ignore]` because they require a network clone
//! (or a pre-existing cache).  Run the full suite with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all
//! ```
//!
//! Run a single repo's suite with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
//! ```
//!
//! The first run of each test will clone the repository (blobless clone) into
//! `tests/.repo-cache/<name>/`.  Subsequent runs reuse the cached clone.
//!
//! To pre-populate the cache manually:
//!
//! ```bash
//! git clone --filter=blob:none https://github.com/Effect-TS/effect \
//!     tests/.repo-cache/effect-ts
//! ```

use integration_tests::harness::{RepoFixture, RepoSpec};
use integration_tests::repos;
use integration_tests::suite::run_standard_suite;

// ---------------------------------------------------------------------------
// Effect-TS/effect
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn effect_ts() {
    let (name, url, commit) = repos::EFFECT_TS;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        // Effect-TS has 35+ packages; use a conservative lower bound.
        min_packages: 10,
        // packages/effect/src/index.ts re-exports almost everything; verify that
        // an internal import resolves correctly.
        sampled_resolution: None,
        // Effect.ts is a high-centrality file; most of the graph depends on it.
        changed_file_rel: "packages/effect/src/index.ts",
        // Hub file — large affected set is expected.
        max_affected_fraction: 0.99,
        max_build_secs: 60,
        // tree-sitter misparses sql<Type>`...` tagged template generics in test files.
        max_parse_errors: 15,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// vercel/turborepo
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn turborepo() {
    let (name, url, commit) = repos::TURBOREPO;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        min_packages: 2,
        sampled_resolution: None,
        // turbo CLI entry point — should affect the build pipeline packages.
        changed_file_rel: "crates/turborepo-lib/src/lib.rs",
        // This is a Rust file; the .ts graph won't contain it, so step 4 is skipped.
        max_affected_fraction: 1.0,
        max_build_secs: 60,
        // tree-sitter TSX grammar misparses `&` in JSX href attributes.
        max_parse_errors: 40,
        // `crates/` contains Rust-crate-generated TypeScript bindings that include
        // invalid syntax (e.g. `field?: ,` with a missing type).  These are
        // auto-generated artefacts, not hand-written TypeScript.
        exclude_path_prefixes: &["crates/"],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// radix-ui/primitives
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn radix_ui() {
    let (name, url, commit) = repos::RADIX_UI;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        // Radix UI has 30+ component packages.
        min_packages: 10,
        sampled_resolution: None,
        // Most Radix source is .tsx; pick a .ts utility if present.
        // Step 4 will be skipped with a warning if not found.
        changed_file_rel: "packages/react-primitive/src/index.ts",
        max_affected_fraction: 0.9,
        max_build_secs: 60,
        // tree-sitter TSX grammar misparses `&` in JSX text and href attributes.
        max_parse_errors: 15,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// trpc/trpc
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn trpc() {
    let (name, url, commit) = repos::TRPC;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        min_packages: 3,
        sampled_resolution: None,
        // Server package index — imported by many downstream packages.
        changed_file_rel: "packages/server/src/index.ts",
        max_affected_fraction: 0.9,
        max_build_secs: 60,
        // tree-sitter TSX grammar misparses `&` in JSX href attributes.
        max_parse_errors: 5,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// shadcn-ui/ui
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn shadcn_ui() {
    let (name, url, commit) = repos::SHADCN_UI;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        // shadcn-ui uses npm workspaces — composite discovery finds packages.
        min_packages: 1,
        sampled_resolution: None,
        // CLI package entry point.
        changed_file_rel: "packages/shadcn/src/index.ts",
        max_affected_fraction: 0.9,
        max_build_secs: 60,
        // tree-sitter TSX grammar misparses `&` in JSX href attributes;
        // shadcn has many fixture/example files with Google Font URLs.
        max_parse_errors: 150,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// remix-run/react-router
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn react_router() {
    let (name, url, commit) = repos::REACT_ROUTER;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        min_packages: 2,
        sampled_resolution: None,
        // Core router package index.
        changed_file_rel: "packages/react-router/src/index.ts",
        max_affected_fraction: 0.9,
        max_build_secs: 60,
        max_parse_errors: 0,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// microsoft/vscode
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn vscode() {
    let (name, url, commit) = repos::VSCODE;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        // VS Code is not a workspace monorepo — it uses a flat src/ layout.
        min_packages: 0,
        sampled_resolution: None,
        // Core base utility — imported transitively by most of the codebase.
        changed_file_rel: "src/vs/base/common/lifecycle.ts",
        // Hub file — large affected set expected.
        max_affected_fraction: 0.99,
        // Large repo — allow generous build time.
        max_build_secs: 120,
        // VS Code uses many complex TS patterns; allow some parse errors.
        max_parse_errors: 50,
        // extensions/ contain auto-generated fixture files and vendored grammars.
        exclude_path_prefixes: &["extensions/"],
    };

    run_standard_suite(&fixture, &spec);
}

// ---------------------------------------------------------------------------
// backstage/backstage
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
fn backstage() {
    let (name, url, commit) = repos::BACKSTAGE;
    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        // Backstage has 500+ packages — use a conservative lower bound.
        min_packages: 100,
        sampled_resolution: None,
        // Core backend package — imported by many plugins.
        changed_file_rel: "packages/backend-common/src/index.ts",
        // Hub file — large affected set expected.
        max_affected_fraction: 0.99,
        // Large repo — allow generous build time.
        max_build_secs: 120,
        // tree-sitter TSX grammar misparses `&` in JSX text and href attributes.
        max_parse_errors: 100,
        exclude_path_prefixes: &[],
    };

    run_standard_suite(&fixture, &spec);
}
