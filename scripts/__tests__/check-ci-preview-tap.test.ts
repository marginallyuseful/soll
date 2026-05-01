/**
 * Tests for the preview-tap CI plumbing lint.
 *
 * Regression guard for the PR #91 mishap on 2026-05-01: the
 * cleanup-homebrew-tap action calls
 * GET /repos/marginallyuseful/soll/pulls/<n> via the App token, so the
 * `actions/create-github-app-token` step in cleanup-preview-tap.yml
 * MUST scope to both the tap and the source repo.
 *
 * Strategy: run the existing `scripts/check-ci-preview-tap.ts` against
 * a temp checkout where we patch `cleanup-preview-tap.yml` with a
 * synthetic `repositories:` value, and assert the script's exit
 * behavior.
 */

import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dir, "..", "..");
const SCRIPT = path.join(REPO_ROOT, "scripts/check-ci-preview-tap.ts");

/**
 * Build a fixture repo containing only the files the lint inspects,
 * patching `cleanup-preview-tap.yml` with the supplied `repositories:`
 * value for the create-github-app-token step.
 */
function makeFixture(repositoriesValue: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "check-ci-preview-tap-"));
  const copy = (rel: string) => {
    const dest = path.join(dir, rel);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(path.join(REPO_ROOT, rel), dest);
  };
  copy(".github/workflows/ci.yml");
  copy("README.md");
  copy("docs/preview-tap-readme.md");

  const cleanupSrc = path.join(REPO_ROOT, ".github/workflows/cleanup-preview-tap.yml");
  const cleanupDest = path.join(dir, ".github/workflows/cleanup-preview-tap.yml");
  fs.mkdirSync(path.dirname(cleanupDest), { recursive: true });
  const orig = fs.readFileSync(cleanupSrc, "utf8");
  // Replace whatever `repositories:` block is present (single-line or
  // block form, with or without the explanatory comment) with the
  // supplied value at the step's 10-space indentation.
  const patched = orig.replace(
    /(          # Token must scope[\s\S]*?\n)?          repositories:(?:[^\n]*\n(?:            [^\n]*\n)*|[^\n]*\n)/,
    `          ${repositoriesValue}\n`,
  );
  fs.writeFileSync(cleanupDest, patched);
  return dir;
}

function runLint(cwd: string): { code: number; stdout: string; stderr: string } {
  const proc = Bun.spawnSync(["bun", SCRIPT], { cwd, stdout: "pipe", stderr: "pipe" });
  return {
    code: proc.exitCode ?? -1,
    stdout: new TextDecoder().decode(proc.stdout),
    stderr: new TextDecoder().decode(proc.stderr),
  };
}

describe("check-ci-preview-tap: app-token repositories scope", () => {
  test("fails when cleanup workflow scopes token only to the tap", () => {
    const fixture = makeFixture("repositories: homebrew-soll-preview");
    const { code, stderr } = runLint(fixture);
    expect(code).not.toBe(0);
    expect(stderr).toMatch(/repositories.*soll/);
  });
});
