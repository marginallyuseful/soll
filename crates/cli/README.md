# soll-cli

The `soll` binary — Soll's command-line interface.

**User guide:** see the [getting started guide](../../docs/guides/getting-started.md) for install and usage.

## Why this crate exists

Provides the user-facing entry point for Soll's affected-set computation. The `soll affected` sub-command accepts changed source files and outputs the affected set as JSON. Dependency-manifest changes (lockfiles, `package.json`) among the changed files are auto-detected — see [Lockfile / manifest handling](#lockfile--manifest-handling) below.

## Architecture position

```
cli crate (soll binary)
    │
    ├── soll-graph   — AffectedSet::compute_with_deps
    ├── soll-lockfile — parse → hash → diff pipeline
    └── soll-core    — Vfs, FileId
```

## How to use

```bash
# Source-file-only affected set:
soll affected --changed src/a.ts src/b.ts

# Lockfile / manifest changes are auto-detected -- no flag needed:
soll affected --changed src/a.ts pnpm-lock.yaml
soll affected --base main

# Bazel labels of the packages with an affected file:
bazel test $(soll affected --base main --format bazel-labels)
```

`--format` is `json` (default) or `bazel-labels`. See the
[getting started guide](../../docs/guides/getting-started.md#run-the-affected-tests-with-bazel)
for the rules of the label output.

## Trace audit

`soll audit` runs one test file under a Node preload that records module loads,
file reads and directory listings. It compares the traced reads with the static
closure that test selection uses for the test.

```bash
soll audit --test test/a.test.mjs -- node --test test/a.test.mjs
soll audit --test test/a.test.mjs --json -- npx vitest run test/a.test.mjs
```

The report lists each static miss (a traced read outside the closure) with its
class, and each over-selection (a closure file that the run did not read). A
miss has one class:

- `module`: a source module outside the closure.
- `config`: a test-runner config, a `package.json` or a lockfile.
- `discovery`: a directory listing.
- `data`: any other file, for example a fixture.

When the command exits with a non-zero code or a signal ends it, the report
sets `incomplete` to `true` (the text report prints an `incomplete:` line). The
run can stop before it reads all files, so the lists of misses and
over-selections can be incomplete.

`soll audit` refuses a node on which the tracer cannot trace the test. The
tracer checks the version of each node process that starts, also a node at an
absolute path. The error text states the accepted versions. A run without a
module load exits non-zero. A run without a module or read record of the test
file exits non-zero too. Node 20 has no `module.registerHooks`, so the
tracer cannot record a module load there. On 24.11.0, a `module.register`
loader fails with `ERR_INVALID_RETURN_PROPERTY_VALUE` when an ESM file imports
a CommonJS file. Two probe tests in `crates/cli/tests/tracer_probe_tests.rs`
run the registerHooks cases, see
[trace coverage](../../docs/trace-coverage.md#node-versions).

The command exits 0 when the audit ran, also with misses. It exits non-zero when
node or the command cannot start. The trace format is documented on
`soll_cli::trace_audit::TraceRecord`.

## Lockfile / manifest handling

When a changed path classifies as a dependency manifest (`pnpm-lock.yaml`,
`package-lock.json`, `yarn.lock`, `bun.lock`, `package.json`, `Cargo.lock`),
`soll affected` handles it automatically — there are no `--lockfile-*` flags:

- **Supported JS lockfiles** are diffed precisely against their base
  pre-image (`--base`, defaulting to `HEAD`): the changed packages feed into
  `AffectedSet::compute_with_deps`, so files importing a bumped dependency
  are correctly included.
- **Cargo files** are handled by the walk in the next section.
- **Everything else** (a bare `package.json` dependency edit, an
  unparseable/unsupported lockfile, or no base pre-image available) is
  conservatively **deopted**: the manifest's package (or the whole
  workspace, for a root manifest) is unioned into the affected set and a
  deopt record is surfaced in the JSON envelope's `data.deopts`. A
  manifest-only change is never silently pruned to an empty affected set.

### Cargo.toml and Cargo.lock

`soll affected` and `cargo nextest-soll` do not select every test for a changed `Cargo.toml` or `Cargo.lock`.
They select the tests of the packages whose resolved dependency closure has a changed entry, and the tests of their dependents in the workspace.
The closure has normal, build and dev dependencies of all targets.
The base is `--base`. Without `--base`, soll cannot know how many commits and edits changed the file, so a changed `Cargo.lock` selects every test and a changed `Cargo.toml` takes the manifest rule that soll had before this Cargo selection.

1. `Cargo.lock`: soll compares the entries of the base and the head by name, version, source, checksum and dependency list.
   It walks up from each changed, added or removed entry to the members, in the base graph and in the head graph.
   The version line of a member entry is ignored, because the manifest change of the member selects it.
   The version line of a path package that is not a member of a read workspace selects its dependents.
   A dependency string without a source names the entry without a source when several entries have the same name and version, as Cargo writes it for a path package.
   A change of the `[metadata]` table of a version 1 lock selects every test, because that table has the checksums and the entries do not.
2. `Cargo.toml`: a changed requirement, feature, `default-features`, `optional`, rename, `git`, `path` or `[workspace.dependencies]` entry starts at that dependency.
   Features unify over the workspace, so the walk selects all members that reach the dependency, also when `Cargo.lock` does not change.
   A change of `features` or `default-features`, a dependency that is added or removed, and a `dep/feature` entry of a `[features]` table, also when the entry is reached through other features of the member, can enable features on the packages below the dependency.
   So the walk also starts at each package below the dependency, in the base graph and in the head graph.
   A workspace without a `Cargo.lock` does not know these packages for a registry dependency, and a change of that kind selects every test.
   With a `Cargo.lock`, a declaration that does not change the feature surface of the dependency over the workspace starts the walk at the declaring member only. The surface is the union of the `features` and the `default-features` of all non-optional declarations.
   An entry of `[workspace.dependencies]` that no member inherits does not start a walk.
   With a `Cargo.lock` on both sides, a change of only the version requirement of a registry dependency selects nothing when the lock closure of the dependency is identical: the same entries, versions, sources, checksums and edges. Without a `Cargo.lock` the selection stays.
   The walk stops at a member that reaches a changed package only by dev dependencies. It selects that member and not its dependents, because a dependent does not build the dev dependencies of the packages below it.
   A change of a dev dependency declaration selects the declaring member without its dependents, and the members that reach the dependency.
3. A change of the `[package]`, `[lib]`, `[bin]`, `[test]`, `[bench]` or `[example]` table of a member selects the member and its dependents.
   This holds for the root package too: its tests are the files that are not in another member and not in an excluded directory.
   A `[workspace.package]` key selects the members that inherit it.
   A change in `[package.metadata]` and in the `clippy` and `rustdoc` tables of `[lints]` selects nothing.
   The keys `documentation`, `keywords`, `categories`, `exclude` and `include`, in `[package]` and in `[workspace.package]`, select nothing. The keys `description`, `homepage`, `repository`, `license`, `license-file`, `readme` and `authors` select the member and its dependents, because Cargo passes them to the code as `CARGO_PKG_*` variables that `env!` reads. The keys `doc` and `doc-scrape-examples` of a target table select nothing.
   A key that moves from `[package]` to `[workspace.package]` with the same value selects nothing.
   A version-only change of a member drops the member and its dependents only when the scan proves that it read each file of the package and found no reader. The change can be `package.version`, an inherited `[workspace.package]` version, or the `version` requirement of a path dependency (the declaring member is the subject then). The scan reads the `.rs`, `.md` and `.txt` files of the member folder. It skips nested packages, other members, `.git`, and folders named `target`, `node_modules` or with a leading dot. Each of these keeps the selection:
   - a skipped folder that has a `.rs` file;
   - a `[lib]`, `[[bin]]`, `[[test]]`, `[[bench]]` or `[[example]]` path to a file that the scan did not read, for example a path outside the member folder;
   - a `mod` declaration, a `path` attribute or an `include!` to a file that the scan did not read, an `include!` of a file that does not end in `.rs`, and an `include!`, `include_str!` or `include_bytes!` without a single literal path or with a path outside the member folder;
   - a call with arguments of a function named `read`, `read_to_string`, `read_dir`, `metadata`, `symlink_metadata`, `canonicalize`, `copy`, `open` or `create` without a single literal path, with any module or type in front of the name (so also `use std::fs as f; f::read_to_string(p)` and `std::io::read_to_string(reader)`) or with none, a function that a `use ... as` renames from one of these names, and a method call `.open(` without a single literal path (so also `OpenOptions::new().read(true).open(p)`). A call of a function that the member declares with one of these names counts too. A mention of one of these names after `fs::`, `io::`, `File::` or `OpenOptions::` that is not a call, for example `let load = std::fs::read;`, keeps the selection unless it is in a `use` declaration. A call without arguments and a method other than `open` do not keep it. A name that a `use` binds to `std::fs`, `std::io`, `File`, `OpenOptions` or one of their functions, under its own name or after `as`, may only have calls with a single literal path in the member. Any other mention of it keeps the selection, for example `.map(read_to_string)`, `.map(f::read_to_string)`, `.map(F::open)`, `.map(slurp)` and `let r = read_to_string; r(p)`. The mention of a type or trait such as `File` or `io::Result` and a call of a function that is not on the list do not keep it. A glob import of `fs` or `io` and a `use` that the scan cannot parse keep the selection. A `pub use` of such a name keeps its member and each member that depends on it, also for a type or a trait such as `File`, `OpenOptions`, `Read`, `BufRead` or `BufReader`, and also under an alias (the alias follows the original name). Only `std::io::SeekFrom`, `std::io::ErrorKind`, `std::io::Error` and `std::io::Result` are exempt, because none of them can read a file;
   - a string `CARGO_PKG_VERSION*` or a `env!` or `option_env!` with a computed name, in a `.rs` file of the member, in a comment, or in a `.md` or `.txt` file of the member;
   - a build script;
   - a string that ends in `Cargo.toml` or `Cargo.lock` unless it is data (an element of an array or a tuple, an argument of `is_match`, `matches`, `contains`, `starts_with`, `ends_with` or `assert*`, or an argument of a macro that the member defines without file access), a program that runs `cargo` or `rustc`, `cargo_metadata`, `env::vars`, a walk of `CARGO_MANIFEST_DIR`, or an `include!`, `include_str!`, `include_bytes!` or `#[path]` that leaves the member directory;
   - a macro, derive or attribute that the member does not define with `macro_rules!` and that is not on the list below.
   A member that the scan proves selects nothing, and its dependents select nothing for it. A member of the workspace with a program that runs cargo with the argument `metadata`, calls `cargo_metadata` or `MetadataCommand`, reads `Cargo.lock` or a manifest outside the member, includes a file outside the member, or has a file that the scan did not read or a read path that it cannot resolve, is selected for any version change in the workspace. A workspace without a `Cargo.lock` and with a patch, replace or config override target keeps the selection, because a new version can change which package a patch replaces.
   The list of macros that never read the package version of the crate that calls them. Each entry is a crate that the member declares as a dependency, and its macros. The sources of the crates were read for `CARGO_PKG`, `env!`, `option_env!` and `env::var`: `log` 0.4.29 (`error`, `warn`, `info`, `debug`, `trace`, `log`, `log_enabled`), `tokio` and `tokio-macros` of the tokio repository at 5b726c6f (`select`, `join`, `try_join`, `pin`, `task_local`, and the attributes `main` and `test`), `tokio-test` 0.4.4 (the `assert_*` macros), `pin-project-lite` 0.2.16 (`pin_project`), `pin-project` 1.1.10 (`pin_project`, `pinned_drop`), `futures-core` 0.3.31 and `futures-util` 0.3.31 (`ready`, `pin_mut`), `automod` 1.0.15 (`dir`, with `syn`, `quote` and `proc-macro2`), `clap_builder` 4.5.47 (`arg` only, not the `crate_*` macros), `serde_derive` (`Serialize`, `Deserialize` and the helper attribute `serde`).
4. A change that is not a dependency and can affect every build selects every test: `[profile]`, `resolver`, the edition of a root package with no explicit resolver, `members`, `exclude`, `default-members`, `[workspace.metadata]`, a `[workspace.lints]` table of a build tool, an unknown table, `rust-toolchain` and `.cargo/config`.
   `[patch]` and `[replace]` start at the replaced dependency when the base graph and the head graph both have it, and select every test when one has not.
   A `[profile]`, `resolver` or other workspace-wide change in a nested workspace selects its members and their path dependents.
   A literal entry that `members` adds or removes selects that member and its dependents in the base graph and in the head graph. A pattern entry selects every test. A removed member manifest selects the members that reached it in the base graph.

Files outside the package folder: the selection of a package also has the files that its Cargo targets, its `mod` declarations with `#[path]`, its `include!`, `include_str!` and `include_bytes!` calls, and its symbolic links name.
A literal `#[path = "..."]` or include that sits in the tokens of a macro call or a `macro_rules!` body counts, as does a `cfg_attr(..., path = "...")` on a `mod` item without a body.
These forms keep the selection of main (every file) with a reason in `data.deopts`: a `path =` in the tokens of a macro, an attribute that a macro builds from fragments (`#[$name = $value]`), a comment between `path` and `=`, a `cfg_attr` path on an inline module, a `#[path]` inline module that has a macro call in its body, a Cargo target file that crosses a symbolic link, and any of these in a path dependency of the package, direct or indirect, or in a file that such a dependency reaches (also through a target file outside its folder).
A file that such a path names belongs to the package that names it, also in the folder of a path dependency or of the root package.
A symbolic link to a folder adds the files below the target folder.
An `include!` with an argument that soll cannot resolve (for example `include!(env!("NAME"))`) can name any file, so the selection of the lock bump covers the whole workspace, as it did before this Cargo selection.
An `include!` below `OUT_DIR` depends on the build script and the manifest of the package.

A `Cargo.toml` or `Cargo.lock` that the commit adds has an empty base text. All its entries count as added.
`cargo nextest-soll` reads only Cargo files, `build.rs` and the Rust build configuration. A change of `package.json`, a JS lock file or a Bazel file selects no Rust test.

A file that does not parse, a manifest with no base text because the base commit cannot be read, a lock that does not list a member, a lock dependency that does not resolve and a dependency that no graph has select every test.
The deopt record in `data.deopts` has the reason, which starts with `rule 1` to `rule 4`.

The graph comes from `Cargo.lock`.
A workspace without a `Cargo.lock` uses the declared dependencies of the members and of the path packages that they name.
This graph does not know the closure of a registry dependency.
When it has a patch, a replace or a config path override, a change that reaches an override target selects every test.
The reason: a registry crate of the closure can depend on the patched package, and the manifests do not show that edge.
On 996 commits of tokio, clap, serde, ripgrep and soll, the walk without this rule gives the same selection on all but 1 of the 396 tokio and serde commits.

Known limits:

- A test that starts a program of another package at run time, for example with `cargo run -p other`, has no edge in the package graph. Soll does not select it when only a dependency of that package changes. A change of a source file of that package selects it, through the import graph. The `CARGO_BIN_EXE_` variable and an artifact dependency name an edge, and soll selects the test.
- A source file of a path package outside the workspaces that soll reads is not a manifest change. The import graph does not select the tests that depend on it.
- `soll-napi` and `soll-jni` read the base with their own code. They keep the select-all result for a changed `Cargo.toml` or `Cargo.lock`.
- Known limit, clap commit 3da07b0e: the lock change adds `defmt` and other entries. They enable `extra-traits` on `syn` for the whole workspace build. The tests of `clap_lex` do not run again, and they pass at both commits. A `Cargo.lock` change that adds an entry can enable features on a package below it, for example `syn`, through feature unification of a build of the whole workspace. Soll selects the members that reach the added entry, not the members that reach only the packages below it. The tests of the other members run with the same code, and the extra features only add items. A build with `-p` does not unify these features.
- A dev dependency can enable features on a package that other members build. A build of the whole workspace unifies them, as in the lock case above. The walk does not select the dependents of the declaring member for this.
- `Cargo.lock` holds the dependency edges of all features and all platforms. A member that reaches a changed entry only through an inactive feature or another platform is selected although its resolved build does not change.
- A lock checksum that changed with no version change selects the members that reach the entry. Cargo itself stops on a checksum that the registry does not confirm.

The sole enable/disable mechanism is `soll.toml`:

```toml
[affected]
manifest-deopt = false  # default: true
```

This is not CLI-only: the same logic (`soll_lockfile::manifest` +
`AffectedSet::apply_deopts`) is shared with the napi and JNI bindings, so
`@soll/jest`, `@soll/vitest`, `@soll/bun`, `@soll/playwright`, and the
Kotlin/Gradle integration all get identical F-1 handling.

## How to develop

```bash
# Build:
cargo build -p soll-cli

# Run CLI tests:
cargo xtask verify --filter lockfile_cli

# Run all tests:
cargo xtask verify
```
