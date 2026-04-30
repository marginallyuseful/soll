# R9 — No resolutions/overrides Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the validator script for R9 ("no `resolutions` or `overrides` in any workspace `package.json`"), audit and fix any current violations (today: zero — see Task 1), wire it into `bun run check` and `cargo xtask verify`'s JS lane.

**Architecture:** A self-contained Bun TypeScript script under `scripts/` that resolves the set of workspace `package.json` files (root + every glob in root's `workspaces` field), parses each, and fails (exit 1) if any contains a `resolutions` or `overrides` key. Tests live under `scripts/test/` and exercise the script as a subprocess against fixture directories. The script is exposed via `bun run check:no-resolutions` and aggregated into `bun run check`. The aggregator runs in CI via `cargo xtask verify`.

**Tech Stack:** Bun, TypeScript, `bun:test`, `Bun.spawn`, `Bun.Glob`.

---

## File Structure

| File | Status | Responsibility |
|---|---|---|
| `scripts/check-no-resolutions.ts` | create | The R9 validator: scans workspace `package.json` files, reports violations, exits 0/1. |
| `scripts/test/check-no-resolutions.test.ts` | create | Integration tests for the validator (subprocess against fixtures). |
| `scripts/test/fixtures/clean/package.json` | create | Fixture: a clean workspace, no violations. |
| `scripts/test/fixtures/clean/pkg-a/package.json` | create | Fixture: workspace member, no violations. |
| `scripts/test/fixtures/with-resolutions/package.json` | create | Fixture: root has `resolutions`. |
| `scripts/test/fixtures/with-overrides-nested/package.json` | create | Fixture: clean root. |
| `scripts/test/fixtures/with-overrides-nested/pkg-bad/package.json` | create | Fixture: workspace member has `overrides`. |
| `package.json` (root) | modify | Add `check:no-resolutions`, `check`, `test:scripts` scripts. |
| `crates/xtask/src/verify.rs` | modify (after line 169) | Add a `bun run check` step to the JS lane. |
| `packages/eslint-plugin-soll/` | not in this plan | Future plans build the ESLint plugin; R9 is script-only. |

Note: `scripts/` is out of scope for the brand-new R1–R11 rules (per spec). Tests live under `scripts/test/` (mirroring the convention R11 will later mandate for in-scope code) so we set the example without being formally bound.

---

## Task 1: Audit current state

**Files:** none (read-only).

- [ ] **Step 1: Run the audit search**

  Run:
  ```bash
  bun scripts/grep.ts "\"resolutions\"" "**/package.json" --limit 0
  ```
  Expected: `[0/0] files, 0 matches`

  Run:
  ```bash
  bun scripts/grep.ts "\"overrides\"" "**/package.json" --limit 0
  ```
  Expected: `[0/0] files, 0 matches`

- [ ] **Step 2: Record findings**

  Confirm: there are zero current violations of R9. The migration is purely forward-looking (lock the door before anyone opens it). Mention this fact in the commit body for Task 8.

---

## Task 2: Create test fixtures

**Files:**
- Create: `scripts/test/fixtures/clean/package.json`
- Create: `scripts/test/fixtures/clean/pkg-a/package.json`
- Create: `scripts/test/fixtures/with-resolutions/package.json`
- Create: `scripts/test/fixtures/with-overrides-nested/package.json`
- Create: `scripts/test/fixtures/with-overrides-nested/pkg-bad/package.json`

- [ ] **Step 1: Write `scripts/test/fixtures/clean/package.json`**

  ```json
  {
    "name": "fixture-clean-root",
    "private": true,
    "workspaces": ["pkg-a"]
  }
  ```

- [ ] **Step 2: Write `scripts/test/fixtures/clean/pkg-a/package.json`**

  ```json
  {
    "name": "fixture-clean-pkg-a",
    "version": "0.0.0",
    "private": true
  }
  ```

- [ ] **Step 3: Write `scripts/test/fixtures/with-resolutions/package.json`**

  ```json
  {
    "name": "fixture-with-resolutions",
    "private": true,
    "resolutions": {
      "react": "18.2.0"
    }
  }
  ```

- [ ] **Step 4: Write `scripts/test/fixtures/with-overrides-nested/package.json`**

  ```json
  {
    "name": "fixture-overrides-nested-root",
    "private": true,
    "workspaces": ["pkg-bad"]
  }
  ```

- [ ] **Step 5: Write `scripts/test/fixtures/with-overrides-nested/pkg-bad/package.json`**

  ```json
  {
    "name": "fixture-overrides-nested-pkg-bad",
    "version": "0.0.0",
    "private": true,
    "overrides": {
      "lodash": "4.17.21"
    }
  }
  ```

- [ ] **Step 6: Verify fixtures parse as valid JSON**

  Run:
  ```bash
  for f in scripts/test/fixtures/*/package.json scripts/test/fixtures/*/*/package.json; do bun -e "JSON.parse(await Bun.file('$f').text()); console.log('ok: $f')"; done
  ```
  Expected: each line begins with `ok:`.

- [ ] **Step 7: Commit fixtures**

  ```bash
  git add scripts/test/fixtures
  git commit -m "test: add fixtures for check-no-resolutions"
  ```

---

## Task 3: Write the failing test (Red)

**Files:**
- Create: `scripts/test/check-no-resolutions.test.ts`

- [ ] **Step 1: Write the test file**

  ```ts
  import { test, expect } from "bun:test";
  import { spawnSync } from "bun";
  import { resolve } from "node:path";

  const SCRIPT = resolve(import.meta.dir, "..", "check-no-resolutions.ts");
  const FIXTURES = resolve(import.meta.dir, "fixtures");

  function runOn(fixture: string, extraArgs: string[] = []) {
    const proc = spawnSync({
      cmd: ["bun", SCRIPT, "--root", resolve(FIXTURES, fixture), ...extraArgs],
      stdout: "pipe",
      stderr: "pipe",
    });
    return {
      exitCode: proc.exitCode ?? -1,
      stdout: new TextDecoder().decode(proc.stdout),
      stderr: new TextDecoder().decode(proc.stderr),
    };
  }

  test("clean fixture exits 0", () => {
    const r = runOn("clean");
    expect(r.exitCode).toBe(0);
  });

  test("with-resolutions fixture exits 1 and reports the file", () => {
    const r = runOn("with-resolutions");
    expect(r.exitCode).toBe(1);
    expect(r.stdout + r.stderr).toContain("with-resolutions/package.json");
    expect(r.stdout + r.stderr).toContain("resolutions");
  });

  test("with-overrides-nested fixture exits 1 and reports the nested file", () => {
    const r = runOn("with-overrides-nested");
    expect(r.exitCode).toBe(1);
    expect(r.stdout + r.stderr).toContain("pkg-bad/package.json");
    expect(r.stdout + r.stderr).toContain("overrides");
  });

  test("--json mode emits parseable JSON on violation", () => {
    const r = runOn("with-resolutions", ["--json"]);
    expect(r.exitCode).toBe(1);
    const parsed = JSON.parse(r.stdout);
    expect(Array.isArray(parsed.violations)).toBe(true);
    expect(parsed.violations.length).toBe(1);
    expect(parsed.violations[0].key).toBe("resolutions");
    expect(parsed.violations[0].file).toContain("with-resolutions/package.json");
  });

  test("--json mode emits parseable JSON on success", () => {
    const r = runOn("clean", ["--json"]);
    expect(r.exitCode).toBe(0);
    const parsed = JSON.parse(r.stdout);
    expect(parsed.violations).toEqual([]);
  });
  ```

- [ ] **Step 2: Run the test and confirm it fails**

  Run:
  ```bash
  bun test scripts/test/check-no-resolutions.test.ts
  ```
  Expected: all 5 tests fail. The exact error will be along the lines of "module not found" or "exit code -1" because `scripts/check-no-resolutions.ts` does not exist yet.

- [ ] **Step 3: Commit the failing test**

  ```bash
  git add scripts/test/check-no-resolutions.test.ts
  git commit -m "test: add failing tests for check-no-resolutions"
  ```

---

## Task 4: Implement the validator (Green)

**Files:**
- Create: `scripts/check-no-resolutions.ts`

- [ ] **Step 1: Write the script**

  ```ts
  #!/usr/bin/env bun
  /**
   * R9 validator: fails if any in-scope `package.json` declares
   * `resolutions` or `overrides`.
   *
   * In-scope set is derived from the root `package.json`'s `workspaces`
   * field (plus the root itself). Spikes and node_modules are never
   * in scope.
   *
   * Usage:
   *   bun scripts/check-no-resolutions.ts [--root <dir>] [--json]
   *
   * Exit codes:
   *   0 — no violations
   *   1 — at least one violation (or fatal error)
   */

  import { parseArgs } from "node:util";
  import { resolve, relative, dirname } from "node:path";
  import { Glob } from "bun";

  interface Violation {
    file: string;
    key: "resolutions" | "overrides";
  }

  interface JsonOutput {
    violations: Violation[];
  }

  const FORBIDDEN_KEYS = ["resolutions", "overrides"] as const;

  async function readPackageJson(absPath: string): Promise<Record<string, unknown> | null> {
    const file = Bun.file(absPath);
    if (!(await file.exists())) return null;
    try {
      return JSON.parse(await file.text()) as Record<string, unknown>;
    } catch {
      return null;
    }
  }

  async function resolveWorkspaceManifests(rootDir: string): Promise<string[]> {
    const rootManifestPath = resolve(rootDir, "package.json");
    const rootManifest = await readPackageJson(rootManifestPath);
    const out: string[] = [rootManifestPath];

    if (rootManifest && Array.isArray(rootManifest.workspaces)) {
      for (const pattern of rootManifest.workspaces as string[]) {
        const glob = new Glob(`${pattern}/package.json`);
        for await (const match of glob.scan({ cwd: rootDir, absolute: false })) {
          out.push(resolve(rootDir, match));
        }
      }
    }

    return out;
  }

  async function checkManifest(absPath: string, rootDir: string): Promise<Violation[]> {
    const manifest = await readPackageJson(absPath);
    if (!manifest) return [];
    const found: Violation[] = [];
    for (const key of FORBIDDEN_KEYS) {
      if (key in manifest) {
        found.push({ file: relative(rootDir, absPath), key });
      }
    }
    return found;
  }

  async function main(): Promise<number> {
    const { values } = parseArgs({
      args: process.argv.slice(2),
      options: {
        root: { type: "string" },
        json: { type: "boolean", default: false },
      },
      strict: true,
    });

    const rootDir = resolve(values.root ?? process.cwd());
    const manifests = await resolveWorkspaceManifests(rootDir);
    const violations: Violation[] = [];
    for (const m of manifests) {
      violations.push(...(await checkManifest(m, rootDir)));
    }

    if (values.json) {
      const out: JsonOutput = { violations };
      process.stdout.write(JSON.stringify(out));
    } else if (violations.length === 0) {
      process.stdout.write(`check-no-resolutions: scanned ${manifests.length} package.json files, 0 violations\n`);
    } else {
      process.stdout.write(`check-no-resolutions: ${violations.length} violation(s)\n`);
      for (const v of violations) {
        process.stdout.write(`  ${v.file}: forbidden key "${v.key}"\n`);
      }
    }

    return violations.length === 0 ? 0 : 1;
  }

  process.exit(await main());
  ```

- [ ] **Step 2: Run the tests and confirm they pass**

  Run:
  ```bash
  bun test scripts/test/check-no-resolutions.test.ts
  ```
  Expected: all 5 tests pass.

- [ ] **Step 3: Run the script against the real repo to confirm clean state**

  Run:
  ```bash
  bun scripts/check-no-resolutions.ts
  ```
  Expected: exit 0; output: `check-no-resolutions: scanned N package.json files, 0 violations` (where N ≈ 14 — root + 9 packages + 1 site + crates/napi + 2-3 .github/actions).

- [ ] **Step 4: Run with --json against the real repo**

  Run:
  ```bash
  bun scripts/check-no-resolutions.ts --json
  ```
  Expected: prints `{"violations":[]}` and exits 0.

- [ ] **Step 5: Commit the implementation**

  ```bash
  git add scripts/check-no-resolutions.ts
  git commit -m "feat: add scripts/check-no-resolutions.ts (R9 validator)"
  ```

---

## Task 5: Add bun run scripts

**Files:**
- Modify: `package.json` (root, lines 9–16) — add three new scripts.

- [ ] **Step 1: Read the current root scripts block**

  Open `package.json`. Current scripts block (lines 9–16):
  ```json
    "scripts": {
      "preinstall": "bash .claude/scripts/eject-symlinked-nm.sh",
      "build": "bun run --filter '*' build",
      "test": "bun run --filter '*' test",
      "typecheck": "bun run --filter '*' typecheck",
      "format": "oxfmt packages/ sites/ crates/napi/ .github/actions/ '!**/dist/**' '!.github/actions/stickydisk/**' '!.github/actions/stickydisk-mount/**' '!.github/actions/stickydisk-commit/**'",
      "format:check": "oxfmt --check packages/ sites/ crates/napi/ .github/actions/ '!**/dist/**' '!.github/actions/stickydisk/**' '!.github/actions/stickydisk-mount/**' '!.github/actions/stickydisk-commit/**'"
    },
  ```

- [ ] **Step 2: Modify the scripts block**

  Replace it with:
  ```json
    "scripts": {
      "preinstall": "bash .claude/scripts/eject-symlinked-nm.sh",
      "build": "bun run --filter '*' build",
      "test": "bun run --filter '*' test",
      "test:scripts": "bun test scripts/test/",
      "typecheck": "bun run --filter '*' typecheck",
      "format": "oxfmt packages/ sites/ crates/napi/ .github/actions/ '!**/dist/**' '!.github/actions/stickydisk/**' '!.github/actions/stickydisk-mount/**' '!.github/actions/stickydisk-commit/**'",
      "format:check": "oxfmt --check packages/ sites/ crates/napi/ .github/actions/ '!**/dist/**' '!.github/actions/stickydisk/**' '!.github/actions/stickydisk-mount/**' '!.github/actions/stickydisk-commit/**'",
      "check:no-resolutions": "bun scripts/check-no-resolutions.ts",
      "check": "bun run check:no-resolutions"
    },
  ```

  (Three additions: `test:scripts` runs the new bun:test suite; `check:no-resolutions` invokes the validator; `check` is the umbrella aggregator that future plans will append to.)

- [ ] **Step 3: Verify each new script runs**

  Run:
  ```bash
  bun run check
  ```
  Expected: exits 0, prints the `check-no-resolutions: scanned … 0 violations` line.

  Run:
  ```bash
  bun run check:no-resolutions
  ```
  Expected: same as above.

  Run:
  ```bash
  bun run test:scripts
  ```
  Expected: 5 tests pass.

- [ ] **Step 4: Commit**

  ```bash
  git add package.json
  git commit -m "feat: wire check-no-resolutions into bun run scripts"
  ```

---

## Task 6: Wire `bun run check` into `cargo xtask verify`

**Files:**
- Modify: `crates/xtask/src/verify.rs` (after line 169, the `for action in [...]` block that runs build/typecheck/test).

- [ ] **Step 1: Read the current JS lane block**

  Open `crates/xtask/src/verify.rs`. The current block (lines 156–169):
  ```rust
      // Workspace package checks: build, typecheck, test.
      // Mirrors the CI check-packages job so local verify catches the same issues.
      for action in ["build", "typecheck", "test"] {
          steps.push(VerifyStep {
              label: format!("bun run --filter './packages/*' {action}"),
              args: vec![
                  "bun".into(),
                  "run".into(),
                  "--filter".into(),
                  "./packages/*".into(),
                  action.into(),
              ],
          });
      }
  ```

- [ ] **Step 2: Append the `bun run check` step**

  Immediately after the closing `}` of the `for` loop above (so before line 171's `if mutants {` block), insert:
  ```rust

      // Cross-file / cross-manifest constraint checks (R9 today; R6/R10/R11 follow).
      // Single aggregator script — adding rules amounts to extending bun run check.
      steps.push(VerifyStep {
          label: "bun run check".to_string(),
          args: vec!["bun".into(), "run".into(), "check".into()],
      });
  ```

- [ ] **Step 3: Build xtask to verify the change compiles**

  Run:
  ```bash
  cargo build -p xtask
  ```
  Expected: builds clean, no warnings.

- [ ] **Step 4: Run cargo fmt + clippy on the changed crate**

  Run:
  ```bash
  cargo fmt --all -- --check
  ```
  Expected: clean.

  Run:
  ```bash
  cargo clippy -p xtask -- -D warnings
  ```
  Expected: clean.

- [ ] **Step 5: Run the JS lane via xtask**

  Run:
  ```bash
  cargo xtask verify --filter '__no_match__'
  ```
  This skips Rust tests but still runs the JS lane, which now includes `bun run check`. Watch the step labels printed by xtask — `bun run check` should appear and pass.

  Expected: success; output includes a line like `▶ bun run check` followed by `check-no-resolutions: scanned … 0 violations`.

- [ ] **Step 6: Commit**

  ```bash
  git add crates/xtask/src/verify.rs
  git commit -m "feat(xtask): run bun run check in verify JS lane"
  ```

---

## Task 7: Run the full verify pipeline

**Files:** none.

- [ ] **Step 1: Run the full verify**

  Run:
  ```bash
  cargo xtask verify
  ```
  Expected: all steps pass, including the new `bun run check`.

- [ ] **Step 2: If anything fails, fix in place and re-run**

  Common failure modes:
  - `bun run check` fails because of an unanticipated workspace member (e.g. `.github/actions/*` that doesn't have a `package.json` under each subdir): adjust the glob expansion in `scripts/check-no-resolutions.ts` to skip directories without a `package.json`.
  - `bun test scripts/test/` fails on CI but not locally: confirm bun version parity (`mise.toml` is the source of truth — check `.mise.toml` at repo root).

---

## Task 8: Open the PR

**Files:** none.

- [ ] **Step 1: Push the branch**

  ```bash
  git push -u origin feat/check-no-resolutions
  ```

- [ ] **Step 2: Open the PR**

  ```bash
  gh pr create --title "feat: enforce R9 — no resolutions/overrides in workspace package.json" --body "$(cat <<'EOF'
  ## Summary
  - Adds \`scripts/check-no-resolutions.ts\` — scans every workspace \`package.json\` and fails if any contains \`resolutions\` or \`overrides\`.
  - Wires the check into \`bun run check\` (new umbrella aggregator) and \`cargo xtask verify\`'s JS lane.
  - Audit at landing time: zero current violations across all in-scope manifests.

  Implements rule R9 from \`docs/superpowers/specs/2026-04-30-frontend-constraints-design.md\`. First of nine sequenced rule landings.

  ## Test plan
  - [ ] \`cargo xtask verify\` passes locally
  - [ ] \`bun run test:scripts\` shows 5 tests passing
  - [ ] CI green
  EOF
  )"
  ```

- [ ] **Step 3: Link the PR back to the spec PR**

  Add a comment on the spec PR (`docs/frontend-constraints-spec`) referencing this PR as the first landing.

---

## Notes for the engineer

- **Bun is the runtime.** `bun:test` is the test framework. `Bun.file`, `Bun.Glob`, `Bun.spawn`/`spawnSync` are native APIs — no `fs`/`path` imports beyond `node:path`/`node:util`.
- **Don't add `dependencies`** to the script. It uses Bun built-ins only. If you find yourself reaching for an npm package, stop and ask.
- **Don't shortcut by hardcoding the workspace list.** Read root `package.json`'s `workspaces` field. This is forward-compatible: when a workspace is added to the field, the scan picks it up automatically.
- **Keep the script general-purpose.** `--root` and `--json` exist precisely so future scripts (R6, R10, R11) can follow the same shape and the test harness pattern is reusable.
- **Don't wrap things in classes or factories.** The script is ~80 lines for a reason. Resist abstraction.
