# Kotlin/JVM Support — Design Brief

## Goal

Extend FileScope to support Kotlin/JVM projects, starting with intra-language affected-set computation and JUnit test selection. Lay groundwork for cross-language e2e test selection (Phase 2) and future languages (Python, then others).

## Phases

- **Phase 1 (this brief):** Kotlin intra-language import graph, affected-set, JUnit filter, Spring route annotation collection. Formalize multi-language traits.
- **Phase 2 (future):** Cross-language e2e test selection. Kotlin repo produces affected annotations, passes them to the Playwright/TS repo which filters e2e tests by impacted routes. Two-step process, never a single invocation across languages.

---

## Architecture Changes

### 1. Formalize `LanguageParser` trait (new — parser has none today)

The parser crate currently exposes `parse_typescript()` as bare functions. Kotlin requires a trait boundary.

```rust
/// Trait for language-specific source file parsing.
///
/// Implementations extract imports, exports, and declarations from source
/// files using language-appropriate parsing (oxc for TS, tree-sitter for Kotlin).
pub trait LanguageParser: Debug + Send + Sync {
    /// Languages this parser handles.
    fn languages(&self) -> &[Language];

    /// Parse a source file into its import/export structure.
    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile;
}
```

Implementations:
- `TypeScriptParser` — wraps existing oxc-based `parse_typescript()`.
- `KotlinParser` — tree-sitter-kotlin. Extracts `import` statements, `package` declarations, class/function declarations.

Location: `crates/parser/src/traits.rs` (new file), trait re-exported from `lib.rs`.

### 2. Kotlin `Resolve` implementation (existing trait)

The `Resolve` trait already exists in `crates/resolver/src/types.rs`:

```rust
pub trait Resolve {
    fn resolve(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic>;
}
```

`KotlinResolver` implements this. Resolution is convention-based:

**Core assumption:** One public declaration per file, file name matches declaration name. This is the Kotlin/IntelliJ convention enforced by most style guides.

When the assumption holds, the resolver only needs the import specifier — no AST or declaration list required. The import specifier contains all information to derive the file path. The full tree-sitter AST is only needed by facts collectors (e.g., Spring route collector for annotation extraction), not for resolution.

**Resolution algorithm:**
1. Parse the import specifier: `com.example.users.UserService` → package `com.example.users`, name `UserService`.
2. Map package to directory: `com/example/users/` relative to source root.
3. Map name to file: `UserService.kt` in that directory.
4. Search source roots (from workspace provider): `src/main/kotlin/com/example/users/UserService.kt`.
5. If the import specifier's package doesn't match any source root in the workspace, resolve as `ResolvedModule::External { package_name }` — same treatment as `node_modules` in TS. The Gradle Tooling API / Maven POM provides the dependency list to distinguish local modules from external packages.

**When convention doesn't hold** (multiple declarations per file, name mismatch):
- The import is `Unresolved` — same as any other resolution failure.
- `filescope diagnose` suggests enabling the declaration index provision for precise resolution.

**Detection:** At parse time, if a file has multiple public top-level declarations or the file name doesn't match the primary declaration, emit a diagnostic.

Location: `crates/resolver/src/kotlin.rs` (new file).

### 3. Declaration index reducer (optional provision)

An optional reducer that builds a full `(package, name) → FileId` index by scanning all parsed declarations. Enables precise resolution when the single-declaration-per-file convention doesn't hold.

Also handles `internal` visibility scoping: when enabled, the index is module-aware and restricts `internal` declarations to their owning Gradle/Maven module.

**Not in the default pipeline.** Activated via config when diagnostics indicate convention violations are frequent.

Location: `crates/resolver/src/kotlin_index.rs` (new file). Wired as a reducer in the graph pipeline.

### 4. Gradle and Maven workspace providers

**Workspace topology** (`WorkspaceTopology`, `WorkspacePackage`) already lives in `crates/core/src/workspace.rs`. Kotlin workspace providers populate these types.

**Maven provider** — static XML parsing in Rust:
- Parse `pom.xml` for `<modules>`, `<dependencies>`, `<groupId>`, `<artifactId>`.
- Source roots: conventional `src/main/kotlin`, `src/test/kotlin`.
- Inter-module dependencies from `<dependency>` elements with matching group/artifact in the reactor.
- No JVM required.

**Gradle provider** — full Gradle Tooling API via JNI:
- Calls into JVM via `crates/jni/` to invoke Gradle Tooling API.
- Extracts: module list, source sets, inter-module dependencies (`implementation(project(":other-module"))`), Kotlin version, source root paths.
- Hard error if JVM is unavailable or Gradle model extraction fails for any reason.
- Supported Gradle versions: current minus 2 (6.x, 7.x, 8.x as of writing).
- JDK 17 minimum.

Location: `crates/discovery/src/gradle.rs`, `crates/discovery/src/maven.rs` (new files).

### 5. Generalize `FactCollector` for multi-language ASTs

The existing `FactCollector` trait in `crates/facts/src/custom/traits.rs` has `CollectorContext` coupled to `oxc_ast::ast::Program`. This must be generalized to support multiple language ASTs.

**Current:**
```rust
pub struct CollectorContext<'a> {
    pub program: &'a oxc_ast::ast::Program<'a>,
    pub source: &'a str,
    pub path: &'a RootRelativePath,
    pub file_id: FileId,
    pub is_tsx: bool,
    pub imports: &'a [ImportRecord],
}
```

**Proposed:** Language-specific AST context via enum.

```rust
pub enum AstContext<'a> {
    TypeScript {
        program: &'a oxc_ast::ast::Program<'a>,
        is_tsx: bool,
    },
    Kotlin {
        tree: &'a tree_sitter::Tree,
    },
    // future: Python, Rust
}

pub struct CollectorContext<'a> {
    pub ast: AstContext<'a>,
    pub source: &'a str,
    pub path: &'a RootRelativePath,
    pub file_id: FileId,
    pub imports: &'a [ImportRecord],
}
```

The shared `FactCollector` trait remains unchanged — each collector declares which `Language`s it handles via `fn languages() -> &[Language]`. The pipeline only invokes a collector when the file's language matches and the `AstContext` variant is available.

Collector implementations and files are named language-first: `kotlin_spring_route.rs`, `typescript_jest_mock.rs`, etc. This makes it clear which language each collector targets.

### 6. Spring route facts collector

A `FactCollector` implementation that extracts `@RequestMapping`/`@GetMapping`/`@PostMapping`/`@PutMapping`/`@DeleteMapping`/`@PatchMapping` annotations from Kotlin files.

**Input:** Kotlin tree-sitter AST.

**Extraction logic:**
1. Find classes with `@RestController` or `@Controller` annotations.
2. Extract class-level `@RequestMapping` path prefix (always a string literal).
3. For each method with `@GetMapping`/`@PostMapping`/etc., extract the path and HTTP method.
4. Compose class prefix + method path into full route.

**Output:** `Annotations` on the `FileFact` with entries like:
```
spring.route → [{ method: "GET", path: "/api/users/{id}" }, ...]
```

**Constraint:** Annotation paths are always string literals. No property placeholders, no string concatenation.

Location: `crates/facts/src/custom/kotlin_spring_route.rs` (new file). Registered in `FactCollectorRegistry`.

### 7. Annotations on affected nodes (no propagation)

Annotations stay on the nodes that directly carry them. No propagation through the graph.

The affected-set output includes rich node representations with annotations for every affected node. The consumer collects all annotations across the affected set to determine impact.

**Example:** A change to `UserRepository.kt` produces this affected set:

```json
{
  "affected": [
    {
      "path": "src/main/kotlin/com/example/UserRepository.kt",
      "annotations": {}
    },
    {
      "path": "src/main/kotlin/com/example/UserService.kt",
      "annotations": {}
    },
    {
      "path": "src/main/kotlin/com/example/UserController.kt",
      "annotations": {
        "spring.route": [
          { "method": "GET", "path": "/api/users/{id}" },
          { "method": "POST", "path": "/api/users" }
        ]
      }
    }
  ]
}
```

`UserController.kt` is in the affected set because it transitively depends on `UserRepository.kt`. Its route annotations come along because every affected node carries its own annotations. The consumer flattens all `spring.route` annotations across the affected set to get the full list of impacted routes — no graph walking needed on the consumer side.

---

## New Crate: `crates/jni/`

JNI bindings for JVM ↔ Rust communication. Parallel to `crates/napi/`.

**Direction: JVM → Rust** (public API for JVM consumers):
- `buildGraph(rootDir, options) → Graph`
- `getAffectedFiles(graph, changedFiles?) → AffectedSet`
- `getAffectedTests(graph, changedFiles?, testFiles?) → String[]`

**Distribution:** Maven Central / Gradle Plugin Portal. Multi-platform native binary JARs with OS/arch classifiers (same pattern as SQLite JDBC, Netty tcnative). Artifact: `dev.filescope:filescope-jni`.

**JUnit filter:** `LauncherDiscoveryRequest` filter that calls `getAffectedTests()` via JNI. Discovers all tests, marks unaffected ones as skipped (visible in reports as "skipped — not affected"). Published as `dev.filescope:filescope-junit`.

### Gradle Tooling API (separate concern)

The Gradle Tooling API call (Rust → JVM) lives in `crates/discovery/src/gradle.rs` as an implementation detail, not in `crates/jni/`. It uses the `jni` crate directly to invoke Gradle's `org.gradle.tooling` API and extract the project model. This is an internal detail of the Gradle workspace provider, not part of the public JVM API surface.

---

## Crate Layout (feature-gated modules)

```
crates/parser/
  src/
    lib.rs              # LanguageParser trait (new), re-exports
    traits.rs           # LanguageParser trait definition (new)
    typescript.rs       # existing, implements LanguageParser
    kotlin.rs           # new, implements LanguageParser
    types.rs            # existing (ParsedFile, ImportRecord, etc.)

crates/resolver/
  src/
    lib.rs              # existing, re-exports
    types.rs            # existing (Resolve trait, ResolvedModule, etc.)
    typescript.rs       # existing, implements Resolve
    kotlin.rs           # new, implements Resolve
    kotlin_index.rs     # new, optional declaration index reducer

crates/discovery/
  src/
    lib.rs              # existing
    traits.rs           # existing (SourceDiscovery trait)
    git.rs              # existing
    explicit.rs         # existing
    gradle.rs           # new, Gradle workspace provider (JNI to Tooling API)
    maven.rs            # new, Maven workspace provider (XML parsing)

crates/facts/
  src/
    custom/
      traits.rs         # existing, generalized CollectorContext with AstContext enum
      kotlin_spring_route.rs  # new, Spring @RequestMapping collector
      # existing: typescript_jest_mock.rs, typescript_react_lazy.rs, typescript_dynamic_require.rs, etc.

crates/jni/             # new crate
  src/
    lib.rs              # JVM → Rust bindings (buildGraph, getAffected*, etc.)

crates/core/
  src/
    category.rs         # add Language::Kotlin variant
    workspace.rs        # existing WorkspaceTopology — used by Gradle/Maven providers
```

Feature flags in `Cargo.toml`:
```toml
[features]
default = ["typescript", "kotlin"]
typescript = ["dep:oxc_parser", "dep:oxc_ast"]
kotlin = ["dep:tree-sitter", "dep:tree-sitter-kotlin"]
```

---

## Language Auto-Detection

FileScope auto-detects languages from project files at the repository root:
- `package.json` → TypeScript
- `Cargo.toml` → Rust
- `build.gradle.kts` / `build.gradle` / `settings.gradle.kts` / `settings.gradle` → Kotlin (Gradle)
- `pom.xml` → Kotlin (Maven)
- `pyproject.toml` / `setup.py` → Python (future)

Auto-detection is the default. Config overrides:

```toml
# filescope.toml
[kotlin]
# kotlin-specific overrides

[typescript]
# ts-specific overrides
```

Mixed-language repos (e.g., monorepo with TS frontend + Kotlin backend) enable all detected languages. The graph contains disconnected subgraphs per language — no cross-language edges.

---

## Known Limitations (v1)

- **Kotlin Multiplatform (KMP):** Out of scope. `expect`/`actual` declarations not supported.
- **Code generation (kapt/KSP):** Generated source files are not tracked. File-level fallback for files that import generated code, with diagnostic.
- **Spring `@Configuration`/`@Bean` wiring:** Not tracked. A change to an `@Bean` method's implementation class may not be detected as affecting consumers of the bean interface. The import graph tracks direct imports only, not Spring's runtime DI wiring.
- **Gradle dynamic configuration:** Handled by the Tooling API (which evaluates the full build script). If Tooling API extraction fails, it's a hard error — no fallback to convention-based parsing.
- **`internal` visibility:** Correctly resolved under the single-declaration-per-file convention (module boundaries prevent ambiguity). Full `internal` handling requires the optional declaration index reducer.
- **Annotation paths:** Only string literals. Property placeholders (`${api.prefix}`) and string concatenation in annotation values are not resolved.

---

## Testing Strategy

**Fixture projects:** Small synthetic Gradle/Maven projects with known import structure. Cover: single-module, multi-module, cross-module dependencies, conventional and non-conventional file layouts, Spring annotations.

**OSS integration tests:** Run against `spring-petclinic` (canonical Spring Boot sample). Validates real-world parser, resolver, and workspace provider behavior.

**Same pattern as existing TS OSS tests:** Located alongside unit tests, cached repos, skippable via env var.

---

## Implementation Order

1. Formalize `LanguageParser` trait — extract from existing TS parser
2. Add `Language::Kotlin` to core
3. Kotlin parser — tree-sitter-kotlin, extract imports/packages/declarations
4. Generalize `FactCollector`'s `CollectorContext` — `AstContext` enum
5. Kotlin resolver — convention-based package→file resolution
6. Maven workspace provider — static XML parsing
7. Gradle workspace provider — JNI to Tooling API
8. Kotlin graph integration — wire into existing pipeline, affected-set works
9. Spring route facts collector — `@RequestMapping` family extraction
10. Rich affected-set output — include annotations on all affected nodes in CLI JSON
11. `crates/jni/` — JVM→Rust binding surface
12. JUnit filter — `LauncherDiscoveryRequest` filter via JNI
13. Declaration index reducer (optional) — for non-conventional codebases
14. OSS integration tests — spring-petclinic

---

## Future: Cross-Language E2E Selection (Phase 2)

The Kotlin repo CI runs `filescope affected --base=main` and extracts impacted route annotations from the output. This route list is passed to the Playwright/TS repo (transport mechanism is external to FileScope). The Playwright repo's FileScope setup receives the impacted routes and filters e2e tests accordingly, combining static URL extraction from test code with runtime route-listening data.

FileScope's role: produce the affected annotations. The cross-repo orchestration and test filtering logic are external concerns.

## Future: Python Support

Python follows the same trait-based pattern:
- `PythonParser` — tree-sitter-python, extract imports/declarations
- `PythonResolver` — module resolution (`from package.module import Class` → file mapping, similar indirection to Kotlin)
- Workspace providers for pip/poetry/uv/setuptools
- Convention-based resolution where possible (Python has `__init__.py`, namespace packages, `src/` layout variants)

Python is planned immediately after Kotlin.
