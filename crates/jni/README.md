# soll-jni

JNI bindings for JVM consumers (Kotlin, Java).

## Why this crate exists

Soll's core is written in Rust. JVM-based build tools (Gradle, Maven) and test frameworks need access to the import graph without shelling out to the CLI. This crate exposes graph building and affected-set queries via JNI, using JSON for cross-language serialization.

## Architecture position

```
JVM consumer (Kotlin/Java)
    │
    ▼  JNI call
soll-jni
    │
    ├── SollJni (testable Rust struct)
    │     ├── build()              → JniGraphResult
    │     ├── get_affected_files() → JniAffectedResult
    │     └── get_affected_tests() → JniAffectedTestsResult
    │
    └── soll-graph, soll-resolver, soll-discovery
```

## JNI API

All functions live on `dev.marginallyuseful.soll.Soll` in Java:

| Method | Input | Output |
|---|---|---|
| `buildGraph(root, filesJson)` | Project root, JSON file list | JSON with fileCount, edgeCount, diagnostics |
| `getAffectedFiles(changedFilesJson)` | JSON array of changed paths | JSON array of affected files |
| `getAffectedTests(changedFilesJson, testFilesJson)` | Changed files + test file list | JSON with `affectedTests` and `bazelChanges`, selected with the `"test"` task |
| `getAffectedFilesForTask(changedFilesJson, task)` | Changed paths + `"test"` or `"typecheck"` | JSON array of affected files |
| `getAffectedTestsForTask(changedFilesJson, testFilesJson, task)` | Changed files, test file list, `"test"` | JSON with `affectedTests` and `bazelChanges`, selected with the `"test"` task. Any other task gives `{ "error": ... }` |

The affected-files result has a `bazelChanges` list of `{ path, kind, package }`, one entry for each changed Bazel file. The list is the same for every task. It is empty when no Bazel file changed.

The affected-tests result has the same `bazelChanges` list next to `affectedTests`. A changed Bazel file selects no test under the `"test"` task. A consumer that runs the selected tests with Bazel reads `bazelChanges` to see these files.

Call `buildGraph` once. The graph is held in a global instance. Subsequent `getAffected*` calls query it.

## How to develop

```bash
cargo nextest run -p soll-jni
cargo xtask verify --filter jni
cargo xtask verify
```
