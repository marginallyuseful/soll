#!/usr/bin/env bun
/**
 * Feeds `tdd-guard-rust` real test evidence so tdd-guard's PreToolUse hook
 * (which reads `.claude/tdd-guard/data/test.json`) sees an accurate
 * red/green state before the next Write/Edit.
 *
 * Plain `cargo xtask verify --filter <expr>` (or raw `cargo nextest run` /
 * `cargo test`) exercises the tests fine but never touches
 * `.claude/tdd-guard/data/test.json`, so the very next Write/Edit gets
 * blocked with "no test output captured" even right after a real failing
 * run. Use this script instead whenever tdd-guard enforcement is active
 * (see CLAUDE.md "TDD and formatting").
 *
 * Two reporter paths are needed because neither alone is reliable here:
 *   - **nextest** (`--message-format libtest-json-plus`, filtered to a
 *     single `test(...)` expression) correctly reports individual
 *     assertion failures, but produces zero JSON test events — and thus a
 *     bogus `"reason": "passed"` — for a RED state caused by a *compile*
 *     error, since the crate never builds far enough to run anything.
 *   - **cargo test** (plain text) correctly reports compiler diagnostics
 *     (`error[E....]`) as a failed "compilation" pseudo-test, but its text
 *     parser does not reliably attribute pass/fail across a mixed run of
 *     several tests in `tdd-guard-rust`'s current release — it can also
 *     regress to `"reason": "passed"` with an empty test list.
 *
 * This script runs nextest first (best signal for assertion failures on a
 * single test). If tdd-guard-rust's resulting `test.json` came back empty
 * despite the underlying run failing, it retries via `cargo test` (best
 * signal for compile errors). Whichever run produced non-empty evidence
 * wins; if both are empty, the last one written is left in place and a
 * warning is printed (this only happens for states this tool cannot yet
 * classify — inspect `.claude/tdd-guard/data/test.json` manually).
 *
 * Usage:
 *   bun scripts/tdd-test.ts '<nextest filter expression>'
 *   bun scripts/tdd-test.ts 'test(classify_recognises_pnpm_lock)'
 *
 * Prefer a filter that matches exactly one test — tdd-guard-rust's cargo
 * text parser gets confused by multi-test runs, and a tight filter also
 * keeps each TDD step's evidence unambiguous.
 *
 * Exits non-zero iff the underlying (nextest) run failed, mirroring the
 * test runner's own exit code.
 */

import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { join } from "node:path";

const filterExpr = process.argv[2];
if (!filterExpr) {
  console.error("usage: bun scripts/tdd-test.ts '<nextest filter expression>'");
  process.exit(2);
}

const projectRoot = process.cwd();
const testJsonPath = join(projectRoot, ".claude/tdd-guard/data/test.json");

function readTestJson(): unknown {
  try {
    return JSON.parse(readFileSync(testJsonPath, "utf8"));
  } catch {
    return undefined;
  }
}

function hasEvidence(parsed: unknown): boolean {
  if (!parsed || typeof parsed !== "object") return false;
  const modules = (parsed as { testModules?: unknown[] }).testModules;
  return Array.isArray(modules) && modules.length > 0;
}

// 1. Try nextest — best signal for assertion failures.
const nextest = spawnSync(
  "cargo",
  ["nextest", "run", "-E", filterExpr, "--message-format", "libtest-json-plus"],
  {
    env: { ...process.env, NEXTEST_EXPERIMENTAL_LIBTEST_JSON: "1" },
    encoding: "utf8",
    maxBuffer: 1024 * 1024 * 64,
  },
);
if (nextest.stderr) process.stderr.write(nextest.stderr);

spawnSync(
  "tdd-guard-rust",
  ["--project-root", projectRoot, "--passthrough", "--runner", "nextest"],
  {
    input: nextest.stdout ?? "",
    encoding: "utf8",
  },
);

const nextestExitOk = nextest.status === 0;
let evidenceOk = hasEvidence(readTestJson());

// 2. If nextest's own run failed (RED) but produced no usable evidence —
//    almost always a compile error — fall back to plain `cargo test`,
//    scoped by package via a best-effort translation of the filter.
if (!nextestExitOk && !evidenceOk) {
  const pkgMatch = filterExpr.match(/package\(([^)]+)\)/);
  const cargoArgs = pkgMatch ? ["-p", pkgMatch[1]] : ["--workspace"];
  const cargoTest = spawnSync("cargo", ["test", ...cargoArgs], {
    encoding: "utf8",
    maxBuffer: 1024 * 1024 * 64,
  });
  const combined = (cargoTest.stdout ?? "") + (cargoTest.stderr ?? "");
  process.stdout.write(combined);
  spawnSync(
    "tdd-guard-rust",
    ["--project-root", projectRoot, "--passthrough", "--runner", "cargo"],
    {
      input: combined,
      encoding: "utf8",
    },
  );
  evidenceOk = hasEvidence(readTestJson());
}

if (!evidenceOk) {
  console.error(
    `warning: tdd-guard-rust captured no test evidence (${testJsonPath} has an empty testModules list). ` +
      "Inspect the file manually before relying on tdd-guard for the next edit.",
  );
}

console.log(readFileSync(testJsonPath, "utf8"));
process.exit(nextest.status ?? 1);
