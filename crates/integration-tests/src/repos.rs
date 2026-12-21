//! Pinned OSS repository constants for the Layer 4 integration test suite.
//!
//! Each constant is a `(name, url, commit)` triple consumed by
//! [`crate::harness::RepoFixture::ensure`].
//!
//! **Commits** are initially set to `"main"` for easy bootstrapping.  Before
//! adding these tests to a CI schedule, pin each to a specific SHA:
//!
//! ```bash
//! git ls-remote https://github.com/Effect-TS/effect HEAD
//! # → copy the SHA and replace "main" in the EFFECT_TS entry
//! ```

/// Effect-TS/effect — 35+ packages, pnpm `workspace:^`, rich `exports` maps, barrel files.
///
/// Exercises workspace resolution at scale: many inter-package dependencies, wildcard
/// `exports` entries, and deep re-export chains.
pub const EFFECT_TS: (&str, &str, &str) =
    ("effect-ts", "https://github.com/Effect-TS/effect", "main");

/// vercel/turborepo — multi-framework monorepo, dual ESM/CJS output, `workspace:*`.
///
/// Exercises tsconfig `extends` inheritance across deeply nested packages and
/// dual-format package resolution.
pub const TURBOREPO: (&str, &str, &str) =
    ("turborepo", "https://github.com/vercel/turborepo", "main");

/// radix-ui/primitives — 30+ React component packages, tsconfig `paths`, inter-component deps.
///
/// Exercises `paths`-based resolution and many small packages that form a dense
/// import graph.  Note: most source files are `.tsx`; the `.ts` subset is still
/// large enough to exercise the resolver.
pub const RADIX_UI: (&str, &str, &str) =
    ("radix-ui", "https://github.com/radix-ui/primitives", "main");

/// trpc/trpc — type-only cross-package imports, complex re-export patterns.
///
/// Exercises `import type` edges and packages that re-export the majority of
/// their surface area through index files.
pub const TRPC: (&str, &str, &str) = ("trpc", "https://github.com/trpc/trpc", "main");

/// shadcn-ui/ui — workspace path aliases, `exports` patterns.
///
/// Exercises non-standard workspace alias patterns and CLI tooling packages
/// alongside UI component packages.
pub const SHADCN_UI: (&str, &str, &str) = ("shadcn-ui", "https://github.com/shadcn-ui/ui", "main");

/// remix-run/react-router — tsconfig `paths` edge cases, mixed CJS/ESM.
///
/// Exercises complex `paths` mappings used to abstract internal package
/// boundaries and version-specific entry points.
pub const REACT_ROUTER: (&str, &str, &str) = (
    "react-router",
    "https://github.com/remix-run/react-router",
    "main",
);

/// microsoft/vscode — ~2.2M lines of TypeScript, deeply layered internal architecture.
///
/// Exercises graph construction at scale: strict layer boundaries (`base/common/browser/
/// electron/main`), extensive barrel re-exports, path aliases, and deep cross-layer
/// import chains.  The single largest pure-TypeScript OSS repository.
pub const VSCODE: (&str, &str, &str) = ("vscode", "https://github.com/microsoft/vscode", "main");

/// backstage/backstage — 500+ packages, pnpm monorepo, ~646k lines of TypeScript.
///
/// Exercises workspace discovery and cross-package resolution at extreme breadth:
/// inter-package dependencies across hundreds of plugins and core packages.
pub const BACKSTAGE: (&str, &str, &str) = (
    "backstage",
    "https://github.com/backstage/backstage",
    "62ddcc9a48d5cc06ad8780945eea6657e4df0c68",
);

/// spring-projects/spring-petclinic — canonical Spring Boot Kotlin sample app.
///
/// Exercises the full Kotlin pipeline: tree-sitter parsing, convention-based
/// resolution, Maven workspace discovery, and Spring route annotation
/// collection against a real-world Spring Boot project.
pub const SPRING_PETCLINIC: (&str, &str, &str) = (
    "spring-petclinic",
    "https://github.com/spring-petclinic/spring-petclinic-kotlin",
    "c8a715b8d1f4cf03b4fee687ea61eed0f3dd26ae",
);

/// laravel/framework — Laravel framework, ~1800 PHP files, PSR-4, rich namespace hierarchy.
///
/// Exercises the full PHP pipeline: custom lexer parsing, namespace-index
/// resolution, Composer workspace discovery, and PHP export collection
/// against a large real-world PSR-4 codebase.
pub const LARAVEL_FRAMEWORK: (&str, &str, &str) = (
    "laravel-framework",
    "https://github.com/laravel/framework",
    "49be9fa4207424902560070094aad8e81493caef",
);

/// matomo-org/matomo — analytics platform, ~4000 PHP files, mixed PSR-4 + classmap.
///
/// Exercises PHP parsing at scale with a codebase that mixes modern PSR-4
/// autoloading with legacy classmap patterns.
pub const MATOMO: (&str, &str, &str) = (
    "matomo",
    "https://github.com/matomo-org/matomo",
    "f87ab20dc91d003f7faf830582c05892498f3970",
);
