#!/usr/bin/env bun
/**
 * Checks that each override of .config/nextest.toml matches exactly one test.
 * Run from the repository root: bun scripts/check-nextest-overrides.ts [config]
 */

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

interface NextestConfig {
  profile?: { default?: { overrides?: { filter?: unknown }[] } };
}

const configPath = process.argv[2] ?? ".config/nextest.toml";

function listScope(filter: string): string[] {
  const match = /package\(([^)]+)\)/.exec(filter);
  return match ? ["-p", match[1]] : ["--workspace"];
}

function check(filter: string): string | null {
  const result = spawnSync(
    "cargo",
    ["nextest", "list", ...listScope(filter), "-E", filter, "--message-format", "oneline"],
    { encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] },
  );
  if (result.status !== 0) {
    return `cargo nextest list for ${filter} exited with ${result.status}`;
  }
  const tests = result.stdout.split("\n").filter((line) => line.trim() !== "");
  console.log(`${filter}: ${tests.length} tests`);
  return tests.length === 1 ? null : `the override filter ${filter} matches ${tests.length} tests, expected 1`;
}

const config = Bun.TOML.parse(readFileSync(configPath, "utf8")) as NextestConfig;
const overrides = config.profile?.default?.overrides ?? [];
const failures: string[] = [];
if (overrides.length === 0) {
  failures.push(`${configPath} has no override in profile.default.overrides`);
}
for (const [index, override] of overrides.entries()) {
  if (typeof override.filter !== "string") {
    failures.push(`override ${index} of ${configPath} has no filter`);
    continue;
  }
  const failure = check(override.filter);
  if (failure) failures.push(failure);
}
for (const failure of failures) {
  console.log(`::error file=${configPath}::${failure}`);
}
process.exit(failures.length === 0 ? 0 : 1);
