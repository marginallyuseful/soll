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
