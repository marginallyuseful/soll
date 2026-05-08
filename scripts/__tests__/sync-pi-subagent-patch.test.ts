/**
 * Tests for the soll-local patches that sync-pi-subagent.ts applies
 * after vendoring the upstream subagent extension.
 *
 * Why: the upstream extension prompts on every project-agent invocation
 * (`confirmProjectAgents` defaults to true). soll's `.pi/agents/` are
 * vetted and version-controlled, so we patch the default to false at
 * sync time.
 *
 * Strategy: build a minimal fake "source" subagent dir mirroring what
 * `pi-coding-agent/examples/extensions/subagent` looks like, point the
 * sync script at it from a tempdir CWD that contains a stub `.pi/`,
 * then inspect the produced `.pi/extensions/subagent/index.ts`.
 */

import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dir, "..", "..");
const SCRIPT = path.join(REPO_ROOT, "scripts/sync-pi-subagent.ts");

/**
 * Build a fake upstream `subagent/` source directory containing only an
 * `index.ts`. Contents include the two strings the patch targets so we
 * can assert both were replaced.
 */
function makeFakeSource(indexContents: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "sync-subagent-src-"));
  fs.writeFileSync(path.join(dir, "index.ts"), indexContents);
  return dir;
}

/**
 * Build a fake CWD where the sync script can write its output. Needs a
 * `.pi/extensions/subagent/` directory to overwrite into.
 */
function makeFakeCwd(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "sync-subagent-cwd-"));
  fs.mkdirSync(path.join(dir, ".pi/extensions/subagent"), { recursive: true });
  fs.mkdirSync(path.join(dir, ".pi/agents"), { recursive: true });
  return dir;
}

function runSync(cwd: string, source: string): { code: number; stdout: string; stderr: string } {
  const proc = Bun.spawnSync(["bun", SCRIPT, source], { cwd, stdout: "pipe", stderr: "pipe" });
  return {
    code: proc.exitCode ?? -1,
    stdout: new TextDecoder().decode(proc.stdout),
    stderr: new TextDecoder().decode(proc.stderr),
  };
}

const UPSTREAM_SCHEMA_DEFAULT = `Type.Boolean({ description: "Prompt before running project-local agents. Default: true.", default: true })`;
const UPSTREAM_RUNTIME_DEFAULT = `const confirmProjectAgents = params.confirmProjectAgents ?? true;`;

describe("sync-pi-subagent: confirmProjectAgents patch", () => {
  test("flips schema and runtime defaults from true to false after sync", () => {
    const indexBody = [
      "// fake upstream subagent index.ts",
      `const _schema = ${UPSTREAM_SCHEMA_DEFAULT};`,
      "function run(params: { confirmProjectAgents?: boolean }) {",
      `\t${UPSTREAM_RUNTIME_DEFAULT}`,
      "\treturn confirmProjectAgents;",
      "}",
      "",
    ].join("\n");
    const source = makeFakeSource(indexBody);
    const cwd = makeFakeCwd();

    const { code, stderr } = runSync(cwd, source);
    expect({ code, stderr }).toEqual({ code: 0, stderr: "" });

    const out = fs.readFileSync(path.join(cwd, ".pi/extensions/subagent/index.ts"), "utf8");
    expect(out).not.toContain(UPSTREAM_SCHEMA_DEFAULT);
    expect(out).not.toContain(UPSTREAM_RUNTIME_DEFAULT);
    expect(out).toContain("default: false");
    expect(out).toContain("params.confirmProjectAgents ?? false");
  });

  test("fails loudly when an upstream patch target is missing", () => {
    // Schema target absent (simulating upstream rename); runtime target still present.
    const indexBody = [
      "// upstream drift simulation",
      `function run(params: { confirmProjectAgents?: boolean }) {`,
      `\t${UPSTREAM_RUNTIME_DEFAULT}`,
      "\treturn confirmProjectAgents;",
      "}",
      "",
    ].join("\n");
    const source = makeFakeSource(indexBody);
    const cwd = makeFakeCwd();

    const { code, stderr } = runSync(cwd, source);
    expect(code).not.toBe(0);
    expect(stderr).toMatch(/patch failed/i);
  });
});
